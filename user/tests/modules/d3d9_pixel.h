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
    TEST(135, d->SetPixelShader(nullptr)==D3D_OK && d->GetPixelShader(&held)==D3D_OK && !held);
    constexpr DWORD plain[]={0x4080c0,0x4080c0,0x4080c0,0x4080c0};
    TEST(136, draw(0xff4080c0,plain));
    return 0;
}
