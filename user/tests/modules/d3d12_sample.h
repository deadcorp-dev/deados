// Exercise descriptor tables, volatile updates and two sampler sources.
#include "draw_tables.h"
#include "draw_static_table.h"
#include "draw_quad.h"
#include "draw_sampled.h"
#include "draw_pair.h"
#include "draw_mixed_pair.h"
#include "draw_tint_first.h"
#include "draw_tint_product.h"
#include "draw_loaded.h"
#include "draw_filtered.h"
#include "draw_modulate.h"
#include "d3d12_mips.h"

static_assert(sizeof(D3D12_SHADER_RESOURCE_VIEW_DESC) == 40);
static_assert(offsetof(D3D12_SHADER_RESOURCE_VIEW_DESC, Texture2D) == 16);
static_assert(sizeof(D3D12_SAMPLER_DESC) == 52 && offsetof(D3D12_SAMPLER_DESC, BorderColor) == 28);
static_assert(sizeof(D3D12_GPU_DESCRIPTOR_HANDLE) == 8);

static int sample_probe(ID3D12Device *dev, ID3D12CommandQueue *queue, IDXGISwapChain3 *chain,
                        ID3D12Resource *target, ID3D12Resource *staging, ID3D12Fence *done, HANDLE event) {
    constexpr auto srv = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    constexpr auto smp = D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER;
    constexpr auto visible = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
    constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    constexpr auto bgra = DXGI_FORMAT_B8G8R8A8_UNORM;
    constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
    constexpr auto pixel = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
    ID3D12DescriptorHeap *cpu = nullptr, *images = nullptr, *samplers = nullptr, *rt = nullptr;
    D3D12_DESCRIPTOR_HEAP_DESC hd = {srv, 3};
    TEST(srv_cpu, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&cpu)) == S_OK && cpu);
    hd.Flags = visible;
    hd.NumDescriptors = 4;
    TEST(srv_heap, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&images)) == S_OK &&
         parent(images, dev) && images->GetDesc().Flags == visible);
    hd.Type = smp;
    hd.NumDescriptors = 11;
    TEST(sampler_heap, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&samplers)) == S_OK &&
         samplers->GetDesc().Type == smp);
    hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    TEST(sample_rtv, dev->CreateDescriptorHeap(&hd, IID_PPV_ARGS(&rt)) == S_OK);
    auto step = dev->GetDescriptorHandleIncrementSize(srv);
    auto sstep = dev->GetDescriptorHandleIncrementSize(smp);
    auto h = rt->GetCPUDescriptorHandleForHeapStart();
    auto base = cpu->GetCPUDescriptorHandleForHeapStart();
    auto table = images->GetCPUDescriptorHandleForHeapStart();
    auto gpu = images->GetGPUDescriptorHandleForHeapStart();
    auto sgpu = samplers->GetGPUDescriptorHandleForHeapStart();
    TEST(gpu_tables, step && sstep && base.ptr && table.ptr && gpu.ptr && sgpu.ptr &&
         gpu.ptr == images->GetGPUDescriptorHandleForHeapStart().ptr);
    dev->CreateRenderTargetView(target, nullptr, h);
    D3D12_SAMPLER_DESC sd = {};
    sd.Filter = D3D12_FILTER_MIN_MAG_MIP_POINT;
    sd.AddressU = D3D12_TEXTURE_ADDRESS_MODE_WRAP;
    sd.AddressV = sd.AddressW = D3D12_TEXTURE_ADDRESS_MODE_CLAMP;
    sd.ComparisonFunc = D3D12_COMPARISON_FUNC_ALWAYS;
    sd.MaxLOD = D3D12_FLOAT32_MAX;
    auto samplerBase = samplers->GetCPUDescriptorHandleForHeapStart();
    dev->CreateSampler(&sd, {samplerBase.ptr + sstep});
    auto limited = sd;
    limited.MinLOD = 2;
    dev->CreateSampler(&limited, {samplerBase.ptr + 2*sstep});
    limited.Filter = D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR;
    limited.MinLOD = 0;
    limited.MaxLOD = .5f;
    limited.MipLODBias = -.25f;
    dev->CreateSampler(&limited, {samplerBase.ptr + 3*sstep});
    auto mixed = sd;
    mixed.MipLODBias = .25f;
    mixed.Filter = D3D12_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT;
    dev->CreateSampler(&mixed, {samplerBase.ptr + 4*sstep});
    mixed.Filter = D3D12_FILTER_MIN_LINEAR_MAG_MIP_POINT;
    dev->CreateSampler(&mixed, {samplerBase.ptr + 5*sstep});
    mixed.MipLODBias = .5f;
    mixed.Filter = D3D12_FILTER_MIN_POINT_MAG_MIP_LINEAR;
    dev->CreateSampler(&mixed, {samplerBase.ptr + 6*sstep});
    mixed.Filter = D3D12_FILTER_MIN_LINEAR_MAG_POINT_MIP_LINEAR;
    dev->CreateSampler(&mixed, {samplerBase.ptr + 7*sstep});
    auto border = sd;
    border.AddressU = D3D12_TEXTURE_ADDRESS_MODE_BORDER;
    border.BorderColor[0] = .25f;
    border.BorderColor[1] = .75f;
    border.BorderColor[2] = .125f;
    border.BorderColor[3] = 1.f;
    dev->CreateSampler(&border, {samplerBase.ptr + 8*sstep});
    border.BorderColor[0] = .75f;
    border.BorderColor[1] = .25f;
    border.BorderColor[2] = .5f;
    border.BorderColor[3] = 0.f;
    dev->CreateSampler(&border, {samplerBase.ptr + 9*sstep});
    auto once = sd;
    once.AddressU = once.AddressV = D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE;
    dev->CreateSampler(&once, {samplerBase.ptr + 10*sstep});
    ID3D12Resource *a = nullptr, *b = nullptr, *upload = nullptr;
    D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
    D3D12_RESOURCE_DESC tex = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 2, 2, 1, 1, rgba,
                               {1, 0}, D3D12_TEXTURE_LAYOUT_UNKNOWN};
    TEST(srv_rgba, dev->CreateCommittedResource(&heap, heaps, &tex, dst, nullptr, IID_PPV_ARGS(&a)) == S_OK);
    tex.Format = bgra;
    TEST(srv_bgra, dev->CreateCommittedResource(&heap, heaps, &tex, dst, nullptr, IID_PPV_ARGS(&b)) == S_OK);
    heap.Type = D3D12_HEAP_TYPE_UPLOAD;
    D3D12_RESOURCE_DESC buf = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 8192, 1, 1, 1,
                               DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    TEST(sample_upload, dev->CreateCommittedResource(&heap, heaps, &buf, generic, nullptr, IID_PPV_ARGS(&upload)) == S_OK);
    UINT *data = nullptr;
    D3D12_RANGE empty = {};
    TEST(sample_map, upload->Map(0, &empty, (void **)&data) == S_OK && data);
    // Multiples of four make the four-tap average exactly representable.
    data[0] = 0xfffc0000; data[1] = 0xff00fc00;
    data[64] = 0xff0000fc; data[65] = 0xff00fcfc;
    data[128] = 0xff00ffff; data[129] = 0xffffffff;
    data[192] = 0xffff00ff; data[193] = 0xff000000;
    auto vertices = reinterpret_cast<float *>(data + 256);
    for (UINT i = 0; i < 4; ++i) {
        vertices[i*4] = i & 1 ? 1.f : -1.f;
        vertices[i*4+1] = i & 2 ? -1.f : 1.f;
        vertices[i*4+2] = float(i & 1);
        vertices[i*4+3] = float(i >> 1);
    }
    D3D12_SHADER_RESOURCE_VIEW_DESC view = {};
    view.Format = rgba;
    view.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
    view.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    view.Texture2D.MipLevels = 1;
    auto before = refs(a);
    dev->CreateShaderResourceView(nullptr, &view, base);
    dev->CreateShaderResourceView(b, nullptr, {base.ptr + step});
    dev->CreateShaderResourceView(a, &view, {base.ptr + 2 * step});
    D3D12_CPU_DESCRIPTOR_HANDLE sources[] = {base, {base.ptr + step}};
    D3D12_CPU_DESCRIPTOR_HANDLE dest = {table.ptr + step};
    UINT count = 2;
    dev->CopyDescriptors(1, &dest, &count, 2, sources, nullptr, srv);
    TEST(srv_weak, refs(a) == before && dev->GetDeviceRemovedReason() == S_OK);
    ID3D12RootSignature *fixed = nullptr, *dynamic = nullptr;
    TEST(static_table, dev->CreateRootSignature(0, draw_static_table, sizeof(draw_static_table), IID_PPV_ARGS(&fixed)) == S_OK);
    TEST(dynamic_table, dev->CreateRootSignature(0, draw_tables, sizeof(draw_tables), IID_PPV_ARGS(&dynamic)) == S_OK);
    D3D12_INPUT_ELEMENT_DESC attr = {"POSITION", 0, DXGI_FORMAT_R32G32B32A32_FLOAT,
                                      0, 0, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0};
    GraphicsDesc p = {};
    p.pRootSignature = fixed;
    p.VS = {draw_quad, sizeof(draw_quad)};
    p.PS = {draw_pair, sizeof(draw_pair)};
    p.InputLayout = {&attr, 1};
    p.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
    p.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
    p.RasterizerState.DepthClipEnable = TRUE;
    p.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
    p.SampleMask = UINT_MAX;
    p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    p.NumRenderTargets = 1;
    p.RTVFormats[0] = bgra;
    p.SampleDesc.Count = 1;
    ID3D12PipelineState *sum = nullptr, *single = nullptr, *linear = nullptr;
    TEST(pair_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&sum)) == S_OK);
    ID3D12PipelineState *mixedSum = nullptr;
    p.PS = {draw_mixed_pair, sizeof(draw_mixed_pair)};
    TEST(pair_mixed_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&mixedSum)) == S_OK);
    ID3D12PipelineState *tintFirst = nullptr, *tintProduct = nullptr;
    p.PS = {draw_tint_first, sizeof(draw_tint_first)};
    TEST(pair_first_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&tintFirst)) == S_OK);
    p.PS = {draw_tint_product, sizeof(draw_tint_product)};
    TEST(pair_product_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&tintProduct)) == S_OK);
    p.VS = {draw_loaded, sizeof(draw_loaded)};
    p.PS = {draw_filtered, sizeof(draw_filtered)};
    TEST(filter_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&linear)) == S_OK);
    p.pRootSignature = dynamic;
    p.VS = {draw_quad, sizeof(draw_quad)};
    p.PS = {draw_sampled, sizeof(draw_sampled)};
    TEST(sample_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&single)) == S_OK);
    ID3D12PipelineState *modulated = nullptr;
    p.PS = {draw_modulate, sizeof(draw_modulate)};
    TEST(modulate_pipeline, dev->CreateGraphicsPipelineState(&p, IID_PPV_ARGS(&modulated)) == S_OK);
    ID3D12CommandAllocator *pool = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    TEST(sample_list, dev->CreateCommandAllocator(direct, IID_PPV_ARGS(&pool)) == S_OK &&
         dev->CreateCommandList(0, direct, pool, sum, IID_PPV_ARGS(&list)) == S_OK);
    auto transition = [&](ID3D12Resource *r, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) {
        D3D12_RESOURCE_BARRIER barrier = {};
        barrier.Transition = {r, 0, from, to};
        list->ResourceBarrier(1, &barrier);
    };
    auto transfer = [&](ID3D12Resource *r, DXGI_FORMAT format, UINT64 offset) {
        D3D12_TEXTURE_COPY_LOCATION from = {upload, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        from.PlacedFootprint = {offset, {format, 2, 2, 1, 256}};
        D3D12_TEXTURE_COPY_LOCATION to = {r, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        transition(r, dst, r == b ? pixel | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE : pixel);
    };
    auto record = [&](UINT pass) {
        bool wrapped = pass == 1 || pass == 3 || pass == 4;
        auto program = pass == 10 ? tintProduct : pass == 9 ? tintFirst :
                       pass == 8 ? mixedSum : pass >= 5 ? sum :
                       pass == 3 ? modulated : wrapped ? single : linear;
        if (pass && (pool->Reset() != S_OK || list->Reset(pool, program) != S_OK)) return false;
        if (!pass) {
            transfer(a, rgba, 0);
            transfer(b, bgra, 512);
        } else if (pass == 3) {
            transition(a, pixel, dst);
            transfer(a, rgba, 0);
        }
        transition(target, common, render);
        float blue[] = {0, 0, 1, pass == 3 ? 17.f/255 : 1.f};
        list->ClearRenderTargetView(h, blue, 0, nullptr);
        list->OMSetRenderTargets(1, &h, FALSE, nullptr);
        list->SetGraphicsRootSignature(wrapped ? dynamic : fixed);
        ID3D12DescriptorHeap *heaps[] = {samplers, images};
        list->SetDescriptorHeaps(2, heaps);
        list->SetGraphicsRootDescriptorTable(0, gpu);
        if (wrapped) list->SetGraphicsRootDescriptorTable(2, {sgpu.ptr + sstep});
        // Rebinding the same heaps must leave the tables intact.
        list->SetDescriptorHeaps(2, heaps);
        float uv[] = {2, 1, 0, 0};
        // The same constants select the blue texel and tint its color
        // and alpha in the pixel shader. Leave the right half untouched.
        float tint[] = {0, 0, 64.f/255, 128.f/255};
        float center[] = {0, 0, .5f, .5f};
        list->SetGraphicsRoot32BitConstants(1, 4, pass == 8 ? center : pass == 3 ? tint : uv, 0);
        D3D12_VIEWPORT vp = {0, 0, 80, 64, 0, 1};
        D3D12_RECT rect = {0, 0, wrapped ? 40 : 80, 64};
        list->RSSetViewports(1, &vp);
        list->RSSetScissorRects(1, &rect);
        D3D12_VERTEX_BUFFER_VIEW vb = {upload->GetGPUVirtualAddress() + 1024, 64, 16};
        list->IASetVertexBuffers(0, 1, &vb);
        list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        list->DrawInstanced(4, 1, 0, 0);
        if (pass == 3) {
            // The same blue texel has alpha 128. Multiplication by .7858
            // gives 101 after rounding. An eight-bit tint gives 100.
            rect.right = 20;
            tint[3] = .7858f;
            list->RSSetScissorRects(1, &rect);
            list->SetGraphicsRoot32BitConstants(1, 4, tint, 0);
            list->DrawInstanced(4, 1, 0, 0);
        } else if (wrapped) {
            if (pass == 4) {
                // In the first 20 columns, U spans -2 to 0 and V spans
                // 0 to -2. Change only the sampler and coordinates.
                float reflect[] = {8, -2, -2, 0};
                rect.right = 20;
                list->RSSetScissorRects(1, &rect);
                list->SetGraphicsRootDescriptorTable(2, {sgpu.ptr + 10*sstep});
                list->SetGraphicsRoot32BitConstants(1, 4, reflect, 0);
                list->DrawInstanced(4, 1, 0, 0);
                list->SetGraphicsRootDescriptorTable(2, {sgpu.ptr + sstep});
                list->SetGraphicsRoot32BitConstants(1, 4, uv, 0);
            }
            rect.left = 40; rect.right = 80;
            list->RSSetScissorRects(1, &rect);
            list->SetGraphicsRootDescriptorTable(0, {gpu.ptr + step});
            list->DrawInstanced(4, 1, 0, 0);
        }
        transition(target, render, src);
        D3D12_TEXTURE_COPY_LOCATION from = {target, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        D3D12_TEXTURE_COPY_LOCATION to = {staging, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        to.PlacedFootprint.Footprint = {bgra, 80, 64, 1, 512};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        transition(target, src, common);
        return list->Close() == S_OK;
    };
    ID3D12Fence *pairDone = nullptr;
    auto check = [&](UINT pass) {
        ID3D12CommandList *lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        auto fence = pass >= 5 ? pairDone : done;
        if (!wait_for(queue, fence, 17 + pass, event) || dev->GetDeviceRemovedReason() != S_OK) return false;
        UINT *mapped = nullptr;
        if (staging->Map(0, nullptr, (void **)&mapped) != S_OK || !mapped) return false;
        bool ok = true;
        constexpr UINT palette[] = {0xffff0000, 0xff00ff00, 0xff00ffff, 0xffffffff,
                                    0xff0000ff, 0xffffff00, 0xffff00ff, 0xff000000};
        for (UINT y = 0; y < 64; ++y)
            for (UINT x = 0; x < 80; ++x) {
                UINT index = (y / 32) * 4 + (pass ? x / 20 : (x < 20 ? 2 : 3));
                if (pass == 1 && x < 20) index ^= 4;
                UINT expected = palette[index];
                if (pass == 1 && x < 40) expected &= 0xfffcfcfc;
                if (pass >= 5) {
                    // Static CLAMP addressing extends the right column.
                    // Add in RGBA, then saturate for the BGRA8 target.
                    // The first upload uses RGBA byte order. The
                    // second upload and readback use BGRA.
                    constexpr UINT rgbaToBgra[] = {0x0000fc, 0x00fc00, 0xfc0000, 0xfcfc00};
                    const UINT i = 2 * (y / 32) + (x >= 20);
                    const UINT a = rgbaToBgra[i];
                    const UINT b = pass == 5 ? palette[2 + 4*(y/32) + (x>=20)] : pass == 6 ? 0 : a;
                    expected = 0xff000000;
                    for (int c = 0; c < 24; c += 8) {
                        const UINT v = (a >> c & 255) + (b >> c & 255);
                        expected |= (v < 255 ? v : 255) << c;
                    }
                }
                if (pass == 8) expected = 0xffffff3f;
                if (pass == 9 || pass == 10) {
                    // Both samples have 252 in each nonzero channel.
                    constexpr UINT tinted[] = {0x4000007d, 0x40003e00, 0x40bb0000, 0x40bb3e00};
                    expected = tinted[2 * (y / 32) + (x >= 20)];
                }
                if (pass == 2) expected = 0xff7e7e3f;
                if (pass == 3) expected = x < 20 ? 0x65000040 : x < 40 ? 0x40000040 : 0x110000ff;
                if (pass == 4 && x < 40) {
                    constexpr UINT alpha[] = {0, 64, 128, 192};
                    const UINT u = x < 20 ? x < 15 : 1;
                    const UINT v = x < 20 ? y >= 16 : y / 32;
                    expected = (palette[4*v + u] & 0x00ffffff) | (alpha[2*v + u] << 24);
                }
                if (mapped[128*y+x] != expected) ok = false;
            }
        staging->Unmap(0, &empty);
        return ok;
    };
    TEST(static_record, record(0));
    TEST(static_pixels, check(0));
    TEST(sample_record, record(1));
    // The 1.0 table is volatile. Replace the null view after Close.
    dev->CopyDescriptorsSimple(1, dest, {base.ptr + 2 * step}, srv);
    TEST(sample_replaced, cpu->Release() == 0 && check(1));
    // After replacing the null first descriptor, exercise two live
    // textures. Change only t4 to a null SRV, then alias t3 and t4.
    TEST(pair_fence, dev->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&pairDone)) == S_OK && pairDone);
    TEST(pair_pixels, record(5) && check(5));
    D3D12_CPU_DESCRIPTOR_HANDLE second = {dest.ptr + step};
    dev->CreateShaderResourceView(nullptr, &view, second);
    TEST(pair_null, record(6) && check(6));
    dev->CreateShaderResourceView(a, &view, second);
    TEST(pair_alias, record(7) && check(7));
    // Keep both aliases. At the center s2 selects yellow while s1
    // averages all four texels, adding 63 to the blue channel.
    TEST(pair_mixed, record(8) && check(8));
    TEST(pair_tint_first, record(9) && check(9));
    TEST(pair_tint_product, record(10) && check(10));
    TEST(pair_tint_drop, tintFirst->Release() == 0 && tintProduct->Release() == 0);
    dev->CreateShaderResourceView(b, nullptr, second);
    TEST(pair_drop, pairDone->Release() == 0 && mixedSum->Release() == 0);
    // The cyan texel in b yields (0.5, 0.5) in the vertex shader.
    // The static linear sampler must average all four texels of a.
    TEST(filter_pixels, record(2) && check(2));
    data[0] = 0x000000ff; data[1] = 0x4000ff00;
    data[64] = 0x80ff0000; data[65] = 0xc000ffff;
    auto patch = reinterpret_cast<BYTE *>(data) + 1536 + 256;
    patch[1] = 99; patch[2] = 193; patch[3] = 87;
    upload->Unmap(0, nullptr);
    TEST(sample_modulate, record(3) && check(3));
    TEST(sample_reupload_once, record(4) && check(4));
    TEST(sample_present, chain->Present(0, 0) == S_OK && wait_for(queue, done, 22, event));
    TEST(sample_index, chain->GetCurrentBackBufferIndex() == 0);
    Sleep(1300);
    // Draw into a packed 3x3 target, sample it, then replace one texel
    // with an offset buffer copy and sample again in the same list.
    auto channels = [&](DXGI_FORMAT format, UINT64 fence) {
        const UINT bytes = format == DXGI_FORMAT_R8G8_UNORM ? 2 : 1;
        const bool alpha = format == DXGI_FORMAT_A8_UNORM;
        auto desc = tex;
        desc.Width = desc.Height = 3;
        desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
        desc.Format = format;
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT layout = {};
        UINT rows = 0;
        UINT64 size = 0, total = 0;
        dev->GetCopyableFootprints(&desc, 0, 1, 2560, &layout, &rows, &size, &total);
        if (rows != 3 || size != 3 * bytes || total != 512 + size || layout.Offset != 2560 ||
            layout.Footprint.RowPitch != 256 || layout.Footprint.Format != format ||
            layout.Footprint.Width != 3 || layout.Footprint.Height != 3 || layout.Footprint.Depth != 1) return false;
        D3D12_HEAP_PROPERTIES props = {D3D12_HEAP_TYPE_DEFAULT};
        ID3D12Resource *image = nullptr, *expanded = nullptr;
        if (dev->CreateCommittedResource(&props, heaps, &desc, render, nullptr, IID_PPV_ARGS(&image)) != S_OK)
            return false;
        desc.Format = bgra;
        if (dev->CreateCommittedResource(&props, heaps, &desc, render, nullptr, IID_PPV_ARGS(&expanded)) != S_OK)
            return false;
        auto state = p;
        state.RTVFormats[0] = format;
        state.PS = {draw_sampled, sizeof(draw_sampled)};
        ID3D12PipelineState *writer = nullptr;
        if (dev->CreateGraphicsPipelineState(&state, IID_PPV_ARGS(&writer)) != S_OK ||
            pool->Reset() != S_OK || list->Reset(pool, writer) != S_OK) return false;
        auto typed = view;
        typed.Format = format;
        dev->CreateShaderResourceView(image, &typed, {table.ptr + 2 * step});
        dev->CreateRenderTargetView(image, nullptr, h);
        const float initial[] = {17.f/255,31.f/255,1,47.f/255};
        const float last[] = {29.f/255,41.f/255,1,53.f/255};
        D3D12_RECT right = {2,0,3,3};
        list->ClearRenderTargetView(h, initial, 0, nullptr);
        list->ClearRenderTargetView(h, last, 1, &right);
        list->OMSetRenderTargets(1, &h, FALSE, nullptr);
        list->SetGraphicsRootSignature(dynamic);
        ID3D12DescriptorHeap *bound[] = {samplers, images};
        list->SetDescriptorHeaps(2, bound);
        list->SetGraphicsRootDescriptorTable(0, gpu);
        list->SetGraphicsRootDescriptorTable(2, {sgpu.ptr + sstep});
        // Read a's green texel with alpha 64.
        float uv[] = {0,0,.75f,.25f};
        list->SetGraphicsRoot32BitConstants(1, 4, uv, 0);
        D3D12_VIEWPORT vp = {0,0,3,3,0,1};
        D3D12_RECT rect = {0,0,2,2};
        list->RSSetViewports(1, &vp);
        list->RSSetScissorRects(1, &rect);
        D3D12_VERTEX_BUFFER_VIEW vb = {upload->GetGPUVirtualAddress() + 1024, 64, 16};
        list->IASetVertexBuffers(0, 1, &vb);
        list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        list->DrawInstanced(4, 1, 0, 0);
        transition(image, render, pixel);
        dev->CreateRenderTargetView(expanded, nullptr, h);
        list->SetPipelineState(single);
        list->OMSetRenderTargets(1, &h, FALSE, nullptr);
        list->SetGraphicsRootDescriptorTable(0, {gpu.ptr + step});
        float identity[] = {1,1,0,0};
        list->SetGraphicsRoot32BitConstants(1, 4, identity, 0);
        rect.right = rect.bottom = 3;
        list->RSSetScissorRects(1, &rect);
        D3D12_TEXTURE_COPY_LOCATION output = {staging, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        D3D12_TEXTURE_COPY_LOCATION packed = {image, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        D3D12_TEXTURE_COPY_LOCATION color = {expanded, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        for (UINT i = 0; i < 2; ++i) {
            if (i) {
                transition(expanded, src, render);
                transition(image, pixel, dst);
                D3D12_TEXTURE_COPY_LOCATION patch = {upload, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
                patch.PlacedFootprint = {1536, {format,2,2,1,256}};
                D3D12_BOX box = {1,1,0,2,2,1};
                list->CopyTextureRegion(&packed, 1, 2, 0, &patch, &box);
                transition(image, dst, pixel);
            }
            list->ClearRenderTargetView(h, initial, 0, nullptr);
            list->DrawInstanced(4, 1, 0, 0);
            transition(expanded, render, src);
            output.PlacedFootprint = {512ull + 1024*i, {bgra,3,3,1,256}};
            list->CopyTextureRegion(&output, 0, 0, 0, &color, nullptr);
        }
        transition(image, pixel, src);
        output.PlacedFootprint = layout;
        list->CopyTextureRegion(&output, 0, 0, 0, &packed, nullptr);
        if (list->Close() != S_OK) return false;
        ID3D12CommandList *lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        if (!wait_for(queue, done, fence, event) || dev->GetDeviceRemovedReason() != S_OK) return false;
        BYTE *mapped = nullptr;
        if (staging->Map(0, nullptr, (void **)&mapped) != S_OK || !mapped) return false;
        bool ok = true;
        for (UINT i = 0; i < 2; ++i)
            for (UINT y = 0; y < 3; ++y)
                for (UINT x = 0; x < 3; ++x) {
                    UINT r = x == 2 ? 29 : y == 2 ? 17 : 0;
                    UINT g = x == 2 ? 41 : y == 2 ? 31 : 255;
                    UINT a = x == 2 ? 53 : y == 2 ? 47 : 64;
                    if (i && x == 1 && y == 2) {
                        r = bytes == 1 ? 99 : 193;
                        g = 87;
                        a = 99;
                    }
                    const BYTE *q = mapped + 512 + 1024*i + 256*y + 4*x;
                    ok &= q[0] == 0 && q[1] == (bytes == 2 ? g : 0) &&
                          q[2] == (alpha ? 0 : r) && q[3] == (alpha ? a : 255);
                    if (i) {
                        q = mapped + 2560 + 256*y + bytes*x;
                        ok &= q[0] == (alpha ? a : r) && (bytes == 1 || q[1] == g);
                    }
                }
        staging->Unmap(0, &empty);
        if (list->Reset(pool, single) != S_OK || list->Close() != S_OK) return false;
        return writer->Release() == 0 && image->Release() == 0 && expanded->Release() == 0 && ok;
    };
    TEST(sample_r8, channels(DXGI_FORMAT_R8_UNORM, 23));
    TEST(sample_rg8, channels(DXGI_FORMAT_R8G8_UNORM, 24));
    TEST(sample_a8, channels(DXGI_FORMAT_A8_UNORM, 25));
    sd.Filter = D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR;
    sd.MipLODBias = .5f;
    dev->CreateSampler(&sd, samplers->GetCPUDescriptorHandleForHeapStart());
    MipProbe mips = {dev, queue, upload, staging, images, samplers, dynamic, single, pool, list, h, done, event};
    TEST(mip_rgba_border, mips.run(rgba, 26));
    TEST(mip_bgra, mips.run(bgra, 27));
    TEST(mip_r8, mips.run(DXGI_FORMAT_R8_UNORM, 28));
    TEST(mip_rg8, mips.run(DXGI_FORMAT_R8G8_UNORM, 29));
    TEST(mip_bc1, mips.run(DXGI_FORMAT_BC1_UNORM, 30));
    TEST(mip_bc2, mips.run(DXGI_FORMAT_BC2_UNORM, 31));
    TEST(mip_bc3, mips.run(DXGI_FORMAT_BC3_UNORM, 32));
    TEST(mip_srgba, mips.run(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, 33));
    TEST(mip_sbgra, mips.run(DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, 34));
    TEST(mip_sbc1, mips.run(DXGI_FORMAT_BC1_UNORM_SRGB, 35));
    TEST(mip_sbc2, mips.run(DXGI_FORMAT_BC2_UNORM_SRGB, 36));
    TEST(mip_sbc3, mips.run(DXGI_FORMAT_BC3_UNORM_SRGB, 37));
    sd.Filter = D3D12_FILTER_MIN_MAG_MIP_LINEAR;
    dev->CreateSampler(&sd, samplers->GetCPUDescriptorHandleForHeapStart());
    TEST(mip_bc4u, mips.run(DXGI_FORMAT_BC4_UNORM, 38));
    TEST(mip_bc4s, mips.run(DXGI_FORMAT_BC4_SNORM, 39));
    TEST(mip_bc5u, mips.run(DXGI_FORMAT_BC5_UNORM, 40));
    TEST(mip_bc5s, mips.run(DXGI_FORMAT_BC5_SNORM, 41));
    TEST(mip_r16u, mips.run(DXGI_FORMAT_R16_UNORM, 42));
    TEST(mip_rg16u, mips.run(DXGI_FORMAT_R16G16_UNORM, 43));
    TEST(mip_r16f, mips.run(DXGI_FORMAT_R16_FLOAT, 44));
    TEST(mip_rg16f, mips.run(DXGI_FORMAT_R16G16_FLOAT, 45));
    TEST(mip_r32f, mips.run(DXGI_FORMAT_R32_FLOAT, 46));
    TEST(mip_rgba16u, mips.run(DXGI_FORMAT_R16G16B16A16_UNORM, 47));
    TEST(mip_rgba16f, mips.run(DXGI_FORMAT_R16G16B16A16_FLOAT, 48));
    TEST(mip_rgb10a2, mips.run(DXGI_FORMAT_R10G10B10A2_UNORM, 49));
    TEST(mip_rg11b10, mips.run(DXGI_FORMAT_R11G11B10_FLOAT, 50));
    TEST(sample_drop, list->Release() == 0 && pool->Release() == 0 && upload->Release() == 0 &&
         a->Release() == 0 && b->Release() == 0 && images->Release() == 0 && samplers->Release() == 0 &&
         rt->Release() == 0 && sum->Release() == 0 && single->Release() == 0 && linear->Release() == 0 &&
         modulated->Release() == 0 && fixed->Release() == 0 &&
         dynamic->Release() == 0 && dev->GetDeviceRemovedReason() == S_OK);
    return 0;
}
