#include "d3d9_instances.h"

// Draw through the SDK vertex and pixel shaders together. The texture and
// pixel constants are already bound. The two stages use c4 independently.
static int vertex_checks(IDirect3DDevice9 *d, IDirect3DSurface9 *source, IDirect3DSurface9 *read,
                         const DWORD *tinted) {
    IDirect3DVertexShader9 *shader=nullptr, *held=nullptr;
    TEST(137, d->GetVertexShader(&held)==D3D_OK && !held);
    TEST(138, d->CreateVertexShader(position_code,&shader)==D3D_OK && shader);
    UINT size=0;
    TEST(139, shader->GetFunction(nullptr,&size)==D3D_OK && size==sizeof(position_code));
    DWORD copy[sizeof(position_code)/4+1];
    copy[size/4]=0x1234aaaa;
    TEST(140, shader->GetFunction(copy,&size)==D3D_OK && size==sizeof(position_code) &&
              copy[size/4]==0x1234aaaa);
    bool exact=true;
    for (UINT i=0;i<size/4;i++) exact &= copy[i]==position_code[i];
    TEST(141, exact && shader->QueryInterface(IID_PPV_ARGS(&held))==D3D_OK && held==shader);
    held->Release();
    IDirect3DDevice9 *device=nullptr;
    TEST(142, shader->GetDevice(&device)==D3D_OK && device==d);
    device->Release();
    TEST(143, d->SetVertexShader(shader)==D3D_OK);
    shader->Release();
    TEST(144, d->GetVertexShader(&held)==D3D_OK && held==shader && d->SetVertexShader(held)==D3D_OK);
    held->Release();

    // Declaration order differs from both the input registers and packed FVF.
    const D3DVERTEXELEMENT9 elements[]={
        {0,0,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_POSITION,0},
        {0,12,D3DDECLTYPE_FLOAT2,0,D3DDECLUSAGE_TEXCOORD,0},
        {0,20,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0}, D3DDECL_END()
    };
    IDirect3DVertexDeclaration9 *decl=nullptr;
    TEST(145, d->CreateVertexDeclaration(elements,&decl)==D3D_OK && decl &&
              d->SetVertexDeclaration(decl)==D3D_OK);
    decl->Release();
    const float matrix[]={.5f,0,0,15.f/64, 0,.5f,0,1.f/64, 0,0,1,0, 0,0,0,1};
    const float flip[]={-1,1,1,0};
    float values[16];
    TEST(146, d->SetVertexShaderConstantF(4,matrix,4)==D3D_OK &&
              d->SetVertexShaderConstantF(12,flip,1)==D3D_OK &&
              d->GetVertexShaderConstantF(4,values,4)==D3D_OK);
    for (int i=0;i<16;i++) exact &= values[i]==matrix[i];
    TEST(147, exact && d->GetPixelShaderConstantF(4,values,1)==D3D_OK &&
              values[0]==0 && values[1]==0 && values[2]==0 && values[3]==0);
    // A vertex constant above the pixel register limit must round trip.
    TEST(148, d->SetVertexShaderConstantF(255,flip,1)==D3D_OK &&
              d->GetVertexShaderConstantF(255,values,1)==D3D_OK &&
              values[0]==-1 && values[1]==1 && values[2]==1 && values[3]==0);
    struct Vertex {float x,y,z,u,v; DWORD color;};
    const Vertex quad[]={{-1,1,.5f,0,0,0xff00ffff},{1,1,.5f,1,0,0xff00ffff},
                         {-1,-1,.5f,0,1,0xff00ffff},{1,-1,.5f,1,1,0xff00ffff}};
    const WORD order[]={0,1,2,2,1,3};
    auto draw=[&](int left,bool flipU,int mode=0) {
        if (d->Clear(0,nullptr,1,0xff1a2b3c,1,0)!=D3D_OK || d->BeginScene()!=D3D_OK ||
            (mode==1 ? d->DrawPrimitive(D3DPT_TRIANGLESTRIP,1,2) :
             mode==2 ? d->DrawIndexedPrimitive(D3DPT_TRIANGLELIST,-2,3,4,0,2) :
             d->DrawIndexedPrimitiveUP(D3DPT_TRIANGLELIST,0,4,2,order,D3DFMT_INDEX16,
                                       quad,sizeof(Vertex)))!=D3D_OK ||
            d->EndScene()!=D3D_OK || d->GetRenderTargetData(source,read)!=D3D_OK) return false;
        D3DLOCKED_RECT lock={};
        if (read->LockRect(&lock,nullptr,D3DLOCK_READONLY)!=D3D_OK) return false;
        bool ok=true;
        for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
            DWORD expected=0x1a2b3c;
            if (x>=left && x<left+32 && y>=16 && y<48) {
                int col=((x-left)/16)^int(flipU);
                expected=tinted[((y-16)/16)*2+col]&0xffff00;
            }
            ok &= (row(lock,y)[x]&0xffffff)==expected;
        }
        return read->UnlockRect()==D3D_OK && ok;
    };
    TEST(149, draw(24,true));
    const float shift[]={.5f,0,0,-17.f/64};
    const float normal[]={1,1,0,0};
    TEST(150, d->SetVertexShaderConstantF(4,shift,1)==D3D_OK &&
              d->SetVertexShaderConstantF(12,normal,1)==D3D_OK && draw(8,false));
    D3DCAPS9 caps;
    TEST(152, d->GetDeviceCaps(&caps)==D3D_OK && caps.MaxStreams>=16);
    const D3DVERTEXELEMENT9 split[]={
        {0,0,D3DDECLTYPE_FLOAT3,0,D3DDECLUSAGE_POSITION,0},
        {3,4,D3DDECLTYPE_FLOAT2,0,D3DDECLUSAGE_TEXCOORD,0},
        {15,0,D3DDECLTYPE_D3DCOLOR,0,D3DDECLUSAGE_COLOR,0}, D3DDECL_END()
    };
    TEST(153, d->CreateVertexDeclaration(split,&decl)==D3D_OK && decl &&
              d->SetVertexDeclaration(decl)==D3D_OK);
    decl->Release();
    // Two views of one managed buffer with different starting offsets.
    // The last stream broadcasts its only color to every vertex.
    IDirect3DVertexBuffer9 *vb=nullptr, *color=nullptr;
    TEST(154, d->CreateVertexBuffer(sizeof(Vertex)*6,0,0,D3DPOOL_MANAGED,&vb,nullptr)==D3D_OK &&
              d->CreateVertexBuffer(4,0,0,D3DPOOL_MANAGED,&color,nullptr)==D3D_OK);
    void *ptr=nullptr;
    TEST(155, vb->Lock(0,0,&ptr,0)==D3D_OK && ptr);
    for (int i=0;i<4;i++) static_cast<Vertex *>(ptr)[i+2]=quad[i];
    TEST(156, vb->Unlock()==D3D_OK && color->Lock(0,0,&ptr,0)==D3D_OK && ptr);
    *static_cast<DWORD *>(ptr)=quad[0].color;
    TEST(157, color->Unlock()==D3D_OK &&
              d->SetStreamSource(0,vb,sizeof(Vertex),sizeof(Vertex))==D3D_OK &&
              d->SetStreamSource(3,vb,sizeof(Vertex)+8,sizeof(Vertex))==D3D_OK &&
              d->SetStreamSource(15,color,0,0)==D3D_OK);
    vb->Release();
    color->Release();
    IDirect3DVertexBuffer9 *current=nullptr;
    UINT offset=0,stride=0,freq=0;
    TEST(158, d->GetStreamSource(3,&current,&offset,&stride)==D3D_OK &&
              current==vb && offset==sizeof(Vertex)+8 && stride==sizeof(Vertex) &&
              d->SetStreamSource(3,current,offset,stride)==D3D_OK);
    current->Release();
    TEST(159, d->GetStreamSource(15,&current,&offset,&stride)==D3D_OK &&
              current==color && !offset && !stride &&
              d->GetStreamSourceFreq(15,&freq)==D3D_OK && freq==1);
    current->Release();
    TEST(160, draw(8,false,1));
    IDirect3DIndexBuffer9 *ib=nullptr;
    TEST(161, d->CreateIndexBuffer(sizeof(order),0,D3DFMT_INDEX16,D3DPOOL_MANAGED,&ib,nullptr)==D3D_OK &&
              ib && ib->Lock(0,0,&ptr,0)==D3D_OK && ptr);
    for (int i=0;i<6;i++) static_cast<WORD *>(ptr)[i]=order[i]+3;
    TEST(162, ib->Unlock()==D3D_OK && d->SetIndices(ib)==D3D_OK);
    ib->Release();
    TEST(163, draw(8,false,2));
    TEST(164, d->SetIndices(nullptr)==D3D_OK && d->SetStreamSource(0,nullptr,0,0)==D3D_OK &&
              d->SetStreamSource(3,nullptr,0,0)==D3D_OK && d->SetStreamSource(15,nullptr,0,0)==D3D_OK);
    // Wide coverage after vertex shading. The current matrix maps these
    // positions to (1,8), (509,9), (9,318) in eighth-pixel units when
    // converted from the integer D3D9 sample convention.
    TEST(165, d->CreateVertexDeclaration(elements,&decl)==D3D_OK && decl &&
              d->SetVertexDeclaration(decl)==D3D_OK);
    decl->Release();
    const Vertex canvas[]={
        {-191.f/128,248.f/128,.5f,.25f,.25f,0xffffffff},
        {317.f/128,247.f/128,.5f,.25f,.25f,0xffffffff},
        {-183.f/128,-62.f/128,.5f,.25f,.25f,0xffffffff},
    };
    TEST(166, d->Clear(0,nullptr,1,0,1,0)==D3D_OK && d->BeginScene()==D3D_OK &&
              d->DrawPrimitiveUP(D3DPT_TRIANGLELIST,1,canvas,sizeof(Vertex))==D3D_OK &&
              d->EndScene()==D3D_OK && d->GetRenderTargetData(source,read)==D3D_OK);
    D3DLOCKED_RECT lock={};
    TEST(167, read->LockRect(&lock,nullptr,D3DLOCK_READONLY)==D3D_OK);
    exact=true;
    for (int y=0;y<64;y++) for (int x=0;x<64;x++) {
        int u=8*x+4,v=8*y+4;
        bool covered=508*(v-8)>u-1 && -500*(v-9)>309*(u-509) && -8*(v-318)>-310*(u-9);
        exact &= (row(lock,y)[x]&0xffffff)==(covered ? tinted[0] : 0u);
    }
    TEST(168, read->UnlockRect()==D3D_OK && exact);
    if (int result=instance_checks(d,source,read)) return result;
    TEST(151, d->SetVertexShader(nullptr)==D3D_OK && d->GetVertexShader(&held)==D3D_OK && !held &&
              d->SetFVF(D3DFVF_XYZRHW|D3DFVF_DIFFUSE|D3DFVF_TEX1)==D3D_OK);
    return 0;
}
