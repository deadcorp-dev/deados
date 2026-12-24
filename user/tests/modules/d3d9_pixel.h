// The SDK compiler emits the ordinary ps_2_0 instruction stream including
// the constant table. GetFunction must preserve that whole byte sequence.
#include "d3d9_shaders.h"
#include "d3d9_vertex.h"
static int pixel_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *source, IDirect3DSurface9 *read) {
    IDirect3DPixelShader9 *shader=nullptr, *held=nullptr;
    TEST(120, d->GetPixelShader(&held)==D3D_OK && !held);
    TEST(121, d->CreatePixelShader(tinted_code,&shader)==D3D_OK && shader);
    UINT size=0;
    TEST(122, shader->GetFunction(nullptr,&size)==D3D_OK && size==sizeof(tinted_code));
    DWORD copy[sizeof(tinted_code)/4+1];
    copy[size/4]=0x1234aaaa;
    TEST(123, shader->GetFunction(copy,&size)==D3D_OK && size==sizeof(tinted_code) &&
              copy[size/4]==0x1234aaaa);
    bool exact=true;
    for (UINT i=0;i<size/4;i++) exact &= copy[i]==tinted_code[i];
    TEST(124, exact && shader->QueryInterface(IID_PPV_ARGS(&held))==D3D_OK && held==shader);
    held->Release();
    IDirect3DDevice9 *device=nullptr;
    TEST(125, shader->GetDevice(&device)==D3D_OK && device==d);
    device->Release();
    const float constants[]={2,.5f,1,1,0,0,0,0};
    float readback[8]={};
    TEST(126, d->SetPixelShaderConstantF(3,constants,2)==D3D_OK &&
              d->GetPixelShaderConstantF(3,readback,2)==D3D_OK);
    for (int i=0;i<8;i++) exact &= constants[i]==readback[i];
    TEST(127, exact && d->SetPixelShader(shader)==D3D_OK);
    shader->Release();
    TEST(128, d->GetPixelShader(&held)==D3D_OK && held==shader && d->SetPixelShader(held)==D3D_OK);
    held->Release();

    constexpr DWORD colors[]={0xff120a56,0xff35fcc0,0xff702040,0xff51c803};
    IDirect3DTexture9 *tex=nullptr;
    D3DLOCKED_RECT lock={};
    TEST(129, d->CreateTexture(2,2,1,0,D3DFMT_A8R8G8B8,D3DPOOL_MANAGED,&tex,nullptr)==D3D_OK &&
              tex && tex->LockRect(0,&lock,nullptr,0)==D3D_OK);
    for (int i=0;i<4;i++) row(lock,i/2)[i%2]=colors[i];
    TEST(130, tex->UnlockRect(0)==D3D_OK && d->SetTexture(0,tex)==D3D_OK &&
              d->SetFVF(D3DFVF_XYZRHW|D3DFVF_DIFFUSE|D3DFVF_TEX1)==D3D_OK);
    tex->Release();
    auto draw = [&](DWORD ink, const DWORD *expected) {
        struct Vertex {float x,y,z,w; DWORD c; float u,v;};
        const Vertex quad[]={{-.5f,-.5f,.5f,1,ink,0,0},{63.5f,-.5f,.5f,1,ink,1,0},
                             {-.5f,63.5f,.5f,1,ink,0,1},{63.5f,63.5f,.5f,1,ink,1,1}};
        if (d->Clear(0,nullptr,1,0,1,0)!=D3D_OK || d->BeginScene()!=D3D_OK ||
            d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,quad,sizeof(Vertex))!=D3D_OK ||
            d->EndScene()!=D3D_OK || d->GetRenderTargetData(source,read)!=D3D_OK ||
            read->LockRect(&lock,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
        bool ok=true;
        for (int y=0;y<64;y++) for (int x=0;x<64;x++)
            ok &= (row(lock,y)[x]&0xffffff)==expected[(y/32)*2+x/32];
        return read->UnlockRect()==D3D_OK && ok;
    };
    constexpr DWORD tinted[]={0xac0512,0xff7e35,0x801070,0x066451};
    TEST(131, draw(0xffffffff,tinted));
    int result=vertex_checks(d,source,read,tinted);
    if (result) return result;
    TEST(132, d->SetTexture(0,nullptr)==D3D_OK &&
              d->CreatePixelShader(projected_code,&shader)==D3D_OK && shader);
    TEST(133, d->SetPixelShader(shader)==D3D_OK);
    shader->Release();
    constexpr DWORD projected[]={0x80bfff,0x80bfff,0x80bfff,0x80bfff};
    TEST(134, draw(0xff4080c0,projected));
    // Independent ps_2_0 constants at c3/c4. Check every pixel after
    // masked scalar operations, a vector comparison and normalization.
    auto arithmetic = [&](const DWORD *code, const float *values, DWORD color, DWORD rgb) {
        IDirect3DPixelShader9 *ps=nullptr;
        if (d->CreatePixelShader(code,&ps)!=D3D_OK || !ps) return false;
        HRESULT hr=d->SetPixelShader(ps);
        ps->Release();
        const DWORD expected[]={rgb,rgb,rgb,rgb};
        return hr==D3D_OK && d->SetPixelShaderConstantF(3,values,2)==D3D_OK && draw(color,expected);
    };
    const float signs[]={1.25f,-.75f,2.125f,-.5f, 0,0,0,0};
    TEST(560, arithmetic(select_channels_code,signs,0xffffffff,0x40bf20));
    const float distances[]={.25f,.125f,.25f,4, 0,0,-16,0};
    TEST(561, arithmetic(metrics_code,distances,0xffffffff,0x9f4040));
    const float normals[]={3,4,0,0, 1,0,1,1};
    TEST(562, arithmetic(mix_normal_code,normals,0xff336699,0xad7a99));
    TEST(135, d->SetPixelShader(nullptr)==D3D_OK && d->GetPixelShader(&held)==D3D_OK && !held);
    constexpr DWORD plain[]={0x4080c0,0x4080c0,0x4080c0,0x4080c0};
    TEST(136, draw(0xff4080c0,plain));

    // Model 3 COLOR inputs carry unclamped floats. The abs modifier
    // and c223 scaling must both happen before the output merger.
    IDirect3DVertexShader9 *vs3=nullptr;
    IDirect3DPixelShader9 *ps3=nullptr;
    TEST(580, d->CreateVertexShader(mapped_vertex_code,&vs3)==D3D_OK && vs3 &&
              d->CreatePixelShader(mapped_range_code,&ps3)==D3D_OK && ps3);
    const float wide[]={-2,.5f,1.5f,1}, narrow[]={.125f,.25f,.5f,1};
    TEST(581, d->SetFVF(D3DFVF_XYZ|D3DFVF_TEX1)==D3D_OK &&
              d->SetVertexShader(vs3)==D3D_OK && d->SetPixelShader(ps3)==D3D_OK &&
              d->SetVertexShaderConstantF(255,wide,1)==D3D_OK &&
              d->SetPixelShaderConstantF(223,narrow,1)==D3D_OK);
    vs3->Release();
    ps3->Release();
    struct Point {float x,y,z,u,v;};
    const Point vertices[]={{-1,1,.5f,0,0},{1,1,.5f,1,0},{-1,-1,.5f,0,1},{1,-1,.5f,1,1}};
    TEST(582, d->Clear(0,nullptr,1,0,1,0)==D3D_OK && d->BeginScene()==D3D_OK &&
              d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,vertices,sizeof(Point))==D3D_OK &&
              d->EndScene()==D3D_OK && d->GetRenderTargetData(source,read)==D3D_OK &&
              read->LockRect(&lock,nullptr,D3DLOCK_READONLY)==D3D_OK);
    bool range=true;
    for (int y=0;y<64;y++) for (int x=0;x<64;x++)
        range &= (row(lock,y)[x]&0xffffff)==0x4020bf;
    TEST(583, read->UnlockRect()==D3D_OK && range);
    // The branch conditions vary across both axes. Test the exact
    // transitions at pixel centers in the untextured software path.
    IDirect3DVertexShader9 *branch=nullptr;
    IDirect3DPixelShader9 *diverge=nullptr;
    const float colors3[]={1,0,0,1, 0,1,0,1};
    const float split[]={.501953125f,.501953125f,1,1};
    TEST(585, d->CreateVertexShader(mapped_branch_vertex_code,&branch)==D3D_OK && branch &&
              d->CreatePixelShader(mapped_diverge_code,&diverge)==D3D_OK && diverge &&
              d->SetVertexShader(branch)==D3D_OK && d->SetPixelShader(diverge)==D3D_OK &&
              d->SetPixelShaderConstantF(3,colors3,2)==D3D_OK &&
              d->SetPixelShaderConstantF(223,split,1)==D3D_OK);
    branch->Release();
    diverge->Release();
    TEST(586, d->BeginScene()==D3D_OK &&
              d->DrawPrimitiveUP(D3DPT_TRIANGLESTRIP,2,vertices,sizeof(Point))==D3D_OK &&
              d->EndScene()==D3D_OK && d->GetRenderTargetData(source,read)==D3D_OK &&
              read->LockRect(&lock,nullptr,D3DLOCK_READONLY)==D3D_OK);
    bool branches=true;
    for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
        DWORD rgb=x>=33 ? 0x8080ff : y>=33 ? 0x00ff00 : 0xff0000;
        branches &= (row(lock,y)[x]&0xffffff)==rgb;
    }
    TEST(587,read->UnlockRect()==D3D_OK && branches);
    TEST(584, d->SetVertexShader(nullptr)==D3D_OK && d->SetPixelShader(nullptr)==D3D_OK);
    return 0;
}
