// Sample full and restricted Texture2D views before and after a copy.
// The raw-byte checks are independent of the sampled colors.
// Raw little-endian texels for the four levels. The five expected
// BGRA8 words cover point samples and a halfway blend of levels 1 and 2.
struct PackedMips {
    DXGI_FORMAT format;
    UINT unit;
    UINT64 texels[4];
    UINT colors[5];
};
static constexpr PackedMips packedMips[] = {
    {DXGI_FORMAT_R16G16B16A16_UNORM, 8,
     {0x080821216464f0f0ull, 0x5454ffff44442710ull, 0xeeee333388888010ull, 0x1313696998981717ull},
     {0x08f06421, 0x542744ff, 0xee808833, 0x13179869, 0xa1536699}},
    // The alpha and red channels mix -0.25 and 0.75. Green mixes 2 and -0.5.
    {DXGI_FORMAT_R16G16B16A16_FLOAT, 8,
     {0x390030003b003400ull, 0xb4003b004000b400ull, 0x3a00b400b8003a00ull, 0x390036003b003000ull},
     {0x9f40df20, 0x0000ffdf, 0xbfbf0000, 0x9f20df60, 0x4040bf50}},
    {DXGI_FORMAT_R10G10B10A2_UNORM, 4,
     {0x53812191, 0x3ff80080, 0x88d542f5, 0xc6502fe7},
     {0x5564124e, 0x002080ff, 0xaabd5423, 0xfff90319, 0x556e6a91}},
    {DXGI_FORMAT_R11G11B10_FLOAT, 4,
     {0x6c1a03b0, 0x681a03e0, 0x781c8000, 0x76180390},
     {0xffdf4060, 0xffff4040, 0xff009fff, 0xff9f20df, 0xffbf709f}},
};

struct MipProbe {
    ID3D12Device *dev;
    ID3D12CommandQueue *queue;
    ID3D12Resource *upload, *staging;
    ID3D12DescriptorHeap *images, *samplers;
    ID3D12RootSignature *root;
    ID3D12PipelineState *pipeline;
    ID3D12CommandAllocator *pool;
    ID3D12GraphicsCommandList *list;
    D3D12_CPU_DESCRIPTOR_HANDLE rtv;
    ID3D12Fence *done;
    HANDLE event;

    bool run(DXGI_FORMAT format, UINT64 fence) {
        constexpr auto render = D3D12_RESOURCE_STATE_RENDER_TARGET;
        constexpr auto pixel = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        constexpr auto all = D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES;
        const bool red = format == DXGI_FORMAT_R8_UNORM;
        const bool rg = format == DXGI_FORMAT_R8G8_UNORM;
        const bool r16 = format == DXGI_FORMAT_R16_UNORM || format == DXGI_FORMAT_R16_FLOAT;
        const bool rg16 = format == DXGI_FORMAT_R16G16_UNORM || format == DXGI_FORMAT_R16G16_FLOAT;
        const bool unorm16 = format == DXGI_FORMAT_R16_UNORM || format == DXGI_FORMAT_R16G16_UNORM;
        const bool r32 = format == DXGI_FORMAT_R32_FLOAT;
        const bool bc1 = format == DXGI_FORMAT_BC1_UNORM || format == DXGI_FORMAT_BC1_UNORM_SRGB;
        const bool bc2 = format == DXGI_FORMAT_BC2_UNORM || format == DXGI_FORMAT_BC2_UNORM_SRGB;
        const bool bc3 = format == DXGI_FORMAT_BC3_UNORM || format == DXGI_FORMAT_BC3_UNORM_SRGB;
        const bool bc4 = format == DXGI_FORMAT_BC4_UNORM || format == DXGI_FORMAT_BC4_SNORM;
        const bool bc5 = format == DXGI_FORMAT_BC5_UNORM || format == DXGI_FORMAT_BC5_SNORM;
        const bool snorm = format == DXGI_FORMAT_BC4_SNORM || format == DXGI_FORMAT_BC5_SNORM;
        const bool bc = bc1 || bc2 || bc3 || bc4 || bc5;
        const bool bgra = format == DXGI_FORMAT_B8G8R8A8_UNORM || format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
        const bool srgb = format == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB || format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB ||
                          format == DXGI_FORMAT_BC1_UNORM_SRGB || format == DXGI_FORMAT_BC2_UNORM_SRGB ||
                          format == DXGI_FORMAT_BC3_UNORM_SRGB;
        const PackedMips *packed = nullptr;
        for (const auto &p : packedMips) if (p.format == format) packed = &p;
        const UINT unit = packed ? packed->unit : bc ? (bc1 || bc4 ? 8 : 16) :
                          red ? 1 : (rg || r16) ? 2 : 4;
        const UINT w = bc ? 12 : 9, h = bc ? 8 : 5;
        D3D12_RESOURCE_DESC tex = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, w, h, 1, 0, format,
                                   {1, 0}, D3D12_TEXTURE_LAYOUT_UNKNOWN};
        D3D12_FEATURE_DATA_FORMAT_INFO info = {format};
        if (dev->CheckFeatureSupport(D3D12_FEATURE_FORMAT_INFO, &info, sizeof(info)) != S_OK ||
            info.PlaneCount != 1) return false;
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT layouts[4] = {};
        UINT rows[4] = {};
        UINT64 bytes[4] = {}, total = 0;
        dev->GetCopyableFootprints(&tex, 0, 4, 2048, layouts, rows, bytes, &total);
        if (total != (bc ? 1536 : 2560) + unit) return false;
        for (UINT i = 0; i < 4; ++i) {
            const auto &p = layouts[i];
            const UINT width = bc ? ((w >> i) + 3) & ~3u : w >> i;
            const UINT height = bc ? ((h >> i) + 3) & ~3u : (h >> i) ? h >> i : 1;
            const UINT stride = bc ? 4 : 1;
            if (p.Offset != 2048 + 512*i + (bc || !i ? 0 : 1024) ||
                p.Footprint.Width != width || p.Footprint.Height != height || p.Footprint.Depth != 1 ||
                p.Footprint.Format != format || p.Footprint.RowPitch != 256 ||
                rows[i] != height / stride || bytes[i] != width / stride * unit) return false;
        }
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT sub[2] = {};
        dev->GetCopyableFootprints(&tex, 1, 2, 99, sub, nullptr, nullptr, &total);
        if (sub[0].Offset != 99 || sub[1].Offset != 611 || total != 512 + bytes[2]) return false;

        ID3D12Resource *source = nullptr, *image = nullptr, *output = nullptr;
        D3D12_HEAP_PROPERTIES heap = {D3D12_HEAP_TYPE_DEFAULT};
        if (dev->CreateCommittedResource(&heap, heaps, &tex, dst, nullptr, IID_PPV_ARGS(&source)) != S_OK ||
            source->GetDesc().MipLevels != 4) return false;
        tex.MipLevels = 4;
        if (dev->CreateCommittedResource(&heap, heaps, &tex, dst, nullptr, IID_PPV_ARGS(&image)) != S_OK)
            return false;
        tex.MipLevels = 1;
        tex.Width = tex.Height = 4;
        tex.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        tex.Flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
        if (dev->CreateCommittedResource(&heap, heaps, &tex, render, nullptr, IID_PPV_ARGS(&output)) != S_OK ||
            pool->Reset() != S_OK || list->Reset(pool, pipeline) != S_OK) return false;
        dev->CreateRenderTargetView(output, nullptr, rtv);

        D3D12_RANGE empty = {};
        BYTE *data = nullptr;
        if (upload->Map(0, &empty, (void **)&data) != S_OK || !data) return false;
        BYTE values[4][16] = {};
        for (UINT i = 0; i < 4; ++i) {
            BYTE *v = values[i];
            if (packed) {
                // Keep this freestanding probe independent of CRT memcpy.
                auto p = reinterpret_cast<const volatile BYTE *>(&packed->texels[i]);
                for (UINT j = 0; j < unit; ++j) v[j] = p[j];
            } else if (bc4 || bc5) {
                // In the first mip each row selects (4,2) for UNORM
                // or (1,2) for SNORM in its first two columns.
                const BYTE ru[] = {255, 96, 160, 224}, gu[] = {55, 255, 0, 255};
                const BYTE rs[] = {127, 96, 224, 127}, gs[] = {64, 224, 112, 48};
                v[0] = snorm ? rs[i] : ru[i];
                if (bc5) v[8] = snorm ? gs[i] : gu[i];
                if (!i) {
                    v[1] = snorm ? 129 : 0;
                    const UINT row = (snorm ? 1 : 4) | (2 << 3);
                    const UINT pair = row | (row << 12);
                    for (UINT j = 0; j < 6; ++j) v[2+j] = BYTE(pair >> (8*(j%3)));
                }
            } else if (r16 || rg16 || r32) {
                // In the linear mip draw, 0.75 and -0.25 must mix to
                // 0.25 and -0.5 and 2.0 must mix to 0.75. The R32 base
                // stores 0.7512, just above the byte rounding boundary.
                const UINT rf[] = {0x3f404ea5, 0x3f400000, 0xbe800000, 0x3e000000};
                const UINT hf[] = {0x34003a00, 0xb8003a00, 0x4000b400, 0x3b003000};
                const UINT un[] = {0x42423030, 0x30302710, 0x90908010, 0x98981717};
                UINT value = r32 ? rf[i] : unorm16 ? un[i] : hf[i];
                for (UINT j = 0; j < unit; ++j) v[j] = BYTE(value >> (8*j));
            } else if (bc) {
                if (bc2) for (UINT k = 0; k < 8; ++k) v[k] = 0x55;
                if (bc3) v[0] = 127;
                const UINT colors[] = {srgb ? 0x8000u : 0xf800u, 0x07e0, 0x001f, 0xffff};
                v[unit - 8] = BYTE(colors[i]);
                v[unit - 7] = BYTE(colors[i] >> 8);
            } else {
                v[bgra ? 2 : 0] = red || rg ? BYTE(32 + 64*i) : i == 0 ? (srgb ? 128 : 255) : i == 3 ? 255 : 0;
                v[1] = i == 1 || i == 3 ? 255 : 0;
                v[bgra ? 0 : 2] = i >= 2 ? 255 : 0;
                v[3] = 255;
            }
            for (UINT y = 0; y < rows[i]; ++y)
                for (UINT x = 0; x < bytes[i]; ++x)
                    data[layouts[i].Offset + y*256 + x] = v[x % unit];
        }
        upload->Unmap(0, nullptr);
        auto barrier = [&](ID3D12Resource *r, UINT mip, D3D12_RESOURCE_STATES before, D3D12_RESOURCE_STATES after) {
            D3D12_RESOURCE_BARRIER b = {};
            b.Transition = {r, mip, before, after};
            list->ResourceBarrier(1, &b);
        };
        D3D12_TEXTURE_COPY_LOCATION from = {upload, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        D3D12_TEXTURE_COPY_LOCATION to = {source, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        for (UINT i = 0; i < 4; ++i) {
            from.PlacedFootprint = layouts[i];
            to.SubresourceIndex = i;
            list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        }
        barrier(source, all, dst, src);
        list->CopyResource(image, source);
        barrier(image, all, dst, pixel);
        const auto step = dev->GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
        const auto sstep = dev->GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER);
        auto table = images->GetCPUDescriptorHandleForHeapStart();
        auto gpu = images->GetGPUDescriptorHandleForHeapStart();
        auto sgpu = samplers->GetGPUDescriptorHandleForHeapStart();
        dev->CreateShaderResourceView(image, nullptr, {table.ptr + step});
        D3D12_SHADER_RESOURCE_VIEW_DESC view = {};
        view.Format = format;
        view.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
        view.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
        view.Texture2D = {1, 2};
        dev->CreateShaderResourceView(image, &view, {table.ptr + 2 * step});
        view.Texture2D = {2, UINT_MAX};
        dev->CreateShaderResourceView(image, &view, {table.ptr + 3 * step});

        list->SetGraphicsRootSignature(root);
        ID3D12DescriptorHeap *bound[] = {samplers, images};
        list->SetDescriptorHeaps(2, bound);
        D3D12_VIEWPORT vp = {0, 0, 4, 4, 0, 1};
        D3D12_RECT rect = {0, 0, 4, 4};
        list->RSSetViewports(1, &vp);
        list->RSSetScissorRects(1, &rect);
        D3D12_VERTEX_BUFFER_VIEW vb = {upload->GetGPUVirtualAddress() + 1024, 64, 16};
        list->IASetVertexBuffers(0, 1, &vb);
        list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        list->OMSetRenderTargets(1, &rtv, FALSE, nullptr);
        D3D12_TEXTURE_COPY_LOCATION out = {staging, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        D3D12_TEXTURE_COPY_LOCATION sampled = {image, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        D3D12_TEXTURE_COPY_LOCATION color = {output, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        enum Filter : UINT { linear, point, minimum, maximum, magLinear, minLinear, magLinearMip, minLinearMip, borderA, borderB };
        auto draw = [&](UINT pass, UINT start, float sy, Filter filter = point) {
            if (pass) barrier(output, 0, src, render);
            const float black[4] = {};
            list->ClearRenderTargetView(rtv, black, 0, nullptr);
            list->SetGraphicsRootDescriptorTable(0, {gpu.ptr + step*start});
            list->SetGraphicsRootDescriptorTable(2, {sgpu.ptr + filter*sstep});
            float uv[] = {0, sy, pass == 7 || pass >= 12 ? .4375f : .45f, .65f};
            if (filter == borderA || filter == borderB) uv[2] = -1.f;
            list->SetGraphicsRoot32BitConstants(1, 4, uv, 0);
            list->DrawInstanced(4, 1, 0, 0);
            barrier(output, 0, render, src);
            out.PlacedFootprint = {1024ull*pass, {tex.Format, 4, 4, 1, 256}};
            list->CopyTextureRegion(&out, 0, 0, 0, &color, nullptr);
        };
        draw(0, 0, 0);
        // Keep the same view and change only the border color. These
        // slots end at 18432, just before the texture readback.
        draw(16, 0, 0, borderA);
        draw(17, 0, 0, borderB);
        // U * 12 - 0.5 = 4.75. Rounding each UNORM tap to a byte
        // before filtering gives 201 instead of 200. The signed
        // pair includes a negative tap which must survive until storage.
        if (bc4 || bc5) {
            draw(7, 0, 0, linear);
            // Constant V magnifies. A one-texel gradient with +0.25
            // bias minifies but still selects level zero.
            draw(12, 0, 0, magLinear);
            draw(13, 0, 0, minLinear);
            draw(14, 0, 4.f/h, magLinear);
            draw(15, 0, 4.f/h, minLinear);
        }
        draw(1, 0, 8.f/h);
        draw(2, 0, 32.f/h);
        // MinLOD 2 forces a magnified sample to read the third level.
        draw(8, 0, 0, minimum);
        // Keep level zero in COPY_DEST while drawing from the other levels.
        barrier(image, 0, pixel, dst);
        draw(3, 1, 16.f);
        draw(4, 1, 4.f/(h >> 1), linear);
        // MaxLOD is relative to the view. A limit of 0.5 on this
        // minified draw must mix resource levels 1 and 2, as in pass 4.
        draw(9, 1, 16.f, maximum);
        draw(10, 1, 4.f/(h >> 1), magLinearMip);
        draw(11, 1, 4.f/(h >> 1), minLinearMip);
        draw(5, 2, 0);
        // The last upload footprint holds one physical block or one texel.
        list->CopyTextureRegion(&sampled, 4, bc ? 4 : 3, 0, &from, nullptr);
        barrier(image, 0, dst, pixel);
        draw(6, 0, 0);
        barrier(image, all, pixel, src);
        for (UINT i = 0; i < 4; ++i) {
            out.PlacedFootprint = layouts[i];
            out.PlacedFootprint.Offset += 16384;
            sampled.SubresourceIndex = i;
            list->CopyTextureRegion(&out, 0, 0, 0, &sampled, nullptr);
        }
        if (list->Close() != S_OK) return false;
        ID3D12CommandList *lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        if (!wait_for(queue, done, fence, event) || dev->GetDeviceRemovedReason() != S_OK) return false;
        if (staging->Map(0, nullptr, (void **)&data) != S_OK || !data) return false;
        bool ok = true;
        // The format supplies zero for absent RGB channels and one for
        // absent alpha (D3D11.3 functional spec, section 7.18.9.1).
        const bool one = red || r16 || r32 || bc4;
        const bool two = rg || rg16 || bc5;
        for (UINT n = 0; n < 2; ++n) {
            const int r = n ? 191 : 64;
            const int g = one ? 0 : n ? 64 : 191;
            const int b = one || two ? 0 : n ? 128 : 32;
            const int a = one || two || format == DXGI_FORMAT_R11G11B10_FLOAT || !n ? 255 : 0;
            for (UINT y = 0; y < 4; ++y)
                for (UINT x = 0; x < 4; ++x) {
                    const BYTE *q = data + 1024*(16+n) + 256*y + 4*x;
                    ok &= q[2] == r && q[1] == g && q[0] == b && q[3] == a;
                }
        }
        const UINT levels[] = {0, 1, 3, 2, 1, 2, 3, 0};
        // Later draws reproduce the point, bilinear and mip-blended
        // colors of the first eight passes with different sampler state.
        const UINT reference[] = {0, 1, 2, 3, 4, 5, 6, 7, 5, 4, 4, 4, 7, 0, 0, 7};
        for (UINT slot = 0; slot < (bc4 || bc5 ? 16u : 12u); ++slot) {
            if (slot == 7 && !bc4 && !bc5) continue;
            const UINT pass = reference[slot];
            const UINT i = levels[pass];
            const bool mix = pass == 4;
            int r = red || rg ? (mix ? 128 : 32 + 64*i) :
                          i == 0 ? (srgb ? (bc ? 59 : 55) : 255) : i == 3 ? 255 : 0;
            int g = red ? 0 : mix ? 128 : i == 1 || i == 3 ? 255 : 0;
            int b = red || rg ? 0 : mix ? 128 : i >= 2 ? 255 : 0;
            int a = bc2 ? 85 : bc3 ? 127 : 255;
            if (packed) {
                UINT color = packed->colors[mix ? 4 : i];
                r = BYTE(color >> 16);
                g = BYTE(color >> 8);
                b = BYTE(color);
                a = BYTE(color >> 24);
            } else if (bc4 || bc5) {
                const int ru[] = {219, 96, 224, 160, 128, 160, 224, 200};
                const int rs[] = {182, 193, 255, 0, 64, 0, 255, 73};
                const int gu[] = {55, 255, 255, 0, 128, 0, 255, 55};
                const int gs[] = {129, 0, 96, 225, 80, 225, 96, 129};
                r = snorm ? rs[pass] : ru[pass];
                g = bc4 ? 0 : snorm ? gs[pass] : gu[pass];
                b = 0;
            } else if (r16 || rg16 || r32) {
                // Rounding the two UNORM16 levels to bytes first would
                // give a midpoint of 83.5 rather than 83.24.
                const int ru[] = {48, 39, 23, 128, 83, 128, 23};
                const int gu[] = {66, 48, 152, 144, 96, 144, 152};
                const int rf[] = {r32 ? 192 : 191, 191, 32, 0, 64, 0, 32};
                const int gf[] = {64, 0, 223, 255, 191, 255, 223};
                r = unorm16 ? ru[pass] : rf[pass];
                g = !rg16 ? 0 : unorm16 ? gu[pass] : gf[pass];
                b = 0;
            }
            for (UINT y = 0; y < 4; ++y)
                for (UINT x = 0; x < 4; ++x) {
                    const BYTE *q = data + 1024*slot + 256*y + 4*x;
                    ok &= q[2] == r && q[1] == g && q[0] == b && q[3] == a;
                }
        }
        for (UINT i = 0; i < 4; ++i)
            for (UINT y = 0; y < rows[i]; ++y)
                for (UINT x = 0; x < bytes[i]; ++x) {
                    const bool patch = !i && y == (bc ? 1 : 3) && x/unit == (bc ? 1 : 4);
                    ok &= data[16384 + layouts[i].Offset + 256*y + x] == values[patch ? 3 : i][x % unit];
                }
        staging->Unmap(0, &empty);
        if (list->Reset(pool, pipeline) != S_OK || list->Close() != S_OK) return false;
        return source->Release() == 0 && image->Release() == 0 && output->Release() == 0 && ok;
    }
};
