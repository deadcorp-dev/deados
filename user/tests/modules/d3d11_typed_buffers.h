namespace typed_buffers {
static void ten(ID3D10Device *d) {
    ID3D10VertexShader *vs=nullptr;
    ID3D10GeometryShader *gs=nullptr;
    ID3D10PixelShader *ps=nullptr;
    check("ten_tb_vs",d->CreateVertexShader(tbVertexUint40_code,sizeof(tbVertexUint40_code),&vs)==S_OK && vs);
    check("ten_tb_gs",d->CreateGeometryShader(tbGeometry40_code,sizeof(tbGeometry40_code),&gs)==S_OK && gs);
    check("ten_tb_ps",d->CreatePixelShader(tbPixel40_code,sizeof(tbPixel40_code),&ps)==S_OK && ps);
    D3D10_BUFFER_DESC b={16,D3D10_USAGE_DEFAULT,D3D10_BIND_SHADER_RESOURCE};
    ID3D10Buffer *buffer=nullptr;
    ID3D10ShaderResourceView *srv=nullptr;
    D3D10_SHADER_RESOURCE_VIEW_DESC desc={DXGI_FORMAT_R16G16_SINT,D3D10_SRV_DIMENSION_BUFFER};
    desc.Buffer.ElementOffset=1;
    desc.Buffer.ElementWidth=3;
    if (check("ten_tb_view",d->CreateBuffer(&b,nullptr,&buffer)==S_OK && buffer &&
              d->CreateShaderResourceView(buffer,&desc,&srv)==S_OK && srv)) {
        D3D10_SHADER_RESOURCE_VIEW_DESC got={};
        srv->GetDesc(&got);
        check("ten_tb_range",got.Format==desc.Format && got.ViewDimension==desc.ViewDimension &&
              got.Buffer.ElementOffset==1 && got.Buffer.ElementWidth==3);
        ID3D10ShaderResourceView *bound=nullptr,*empty=nullptr;
        d->PSSetShaderResources(126,1,&srv);
        d->PSGetShaderResources(126,1,&bound);
        check("ten_tb_bound",bound==srv);
        d->PSSetShaderResources(126,1,&empty);
        if (bound) bound->Release();
    }
    if (srv) srv->Release();
    if (buffer) buffer->Release();
    if (ps) ps->Release();
    if (gs) gs->Release();
    if (vs) vs->Release();
}

static ID3D11ShaderResourceView *view(ID3D11Device *d,ID3D11Buffer *b,DXGI_FORMAT format,
                                      UINT first,UINT count) {
    if (!b) return nullptr;
    D3D11_SHADER_RESOURCE_VIEW_DESC desc={format,D3D11_SRV_DIMENSION_BUFFER};
    desc.Buffer.FirstElement=first;
    desc.Buffer.NumElements=count;
    ID3D11ShaderResourceView *srv=nullptr;
    if (d->CreateShaderResourceView(b,&desc,&srv)!=S_OK) return nullptr;
    return srv;
}

// Read element zero and the first element outside the view. Compare the
// same source bytes used by the IA tests through shader stream output.
static void capture(ID3D11Device *d,ID3D11DeviceContext *c,ID3D11ShaderResourceView *pairs) {
    ID3D11VertexShader *vs[3]={};
    ID3D11GeometryShader *pass=nullptr,*gs=nullptr;
    D3D11_SO_DECLARATION_ENTRY field={0,"COLOR",0,0,4,0};
    UINT stride=16,zero=0;
    const UINT blank[12]={9,9,9,9,9,9,9,9,9,9,9,9};
    auto output=make_buffer(d,blank,sizeof(blank),D3D11_BIND_STREAM_OUTPUT);
    D3D11_BUFFER_DESC rd={sizeof(blank),D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ};
    ID3D11Buffer *read=nullptr;
    check("tb_float",d->CreateVertexShader(tbVertexFloat40_code,sizeof(tbVertexFloat40_code),nullptr,&vs[0])==S_OK && vs[0]);
    check("tb_sint",d->CreateVertexShader(tbVertexSint40_code,sizeof(tbVertexSint40_code),nullptr,&vs[1])==S_OK && vs[1]);
    check("tb_uint",d->CreateVertexShader(tbVertexUint40_code,sizeof(tbVertexUint40_code),nullptr,&vs[2])==S_OK && vs[2]);
    check("tb_geometry",d->CreateGeometryShaderWithStreamOutput(tbGeometry40_code,sizeof(tbGeometry40_code),
          &field,1,&stride,1,0,nullptr,&gs)==S_OK && gs);
    if (check("tb_capture",output && d->CreateBuffer(&rd,nullptr,&read)==S_OK && read &&
        d->CreateGeometryShaderWithStreamOutput(tbVertexFloat40_code,sizeof(tbVertexFloat40_code),
        &field,1,&stride,1,0,nullptr,&pass)==S_OK && pass)) {
        c->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
        c->IASetInputLayout(nullptr);
        c->PSSetShader(nullptr,nullptr,0);
        auto draw=[&](UINT stage,ID3D11GeometryShader *geometry,auto compare) {
            c->VSSetShader(vs[stage],nullptr,0);
            c->GSSetShader(geometry,nullptr,0);
            c->UpdateSubresource(output,0,nullptr,blank,0,0);
            c->SOSetTargets(1,&output,&zero);
            c->Draw(geometry==pass?2:1,0);
            c->SOSetTargets(0,nullptr,nullptr);
            c->CopyResource(read,output);
            D3D11_MAPPED_SUBRESOURCE map={};
            if (c->Map(read,0,D3D11_MAP_READ,0,&map)!=S_OK) return false;
            bool ok=map.pData && compare((const UINT *)map.pData);
            c->Unmap(read,0);
            return ok;
        };
        ID3D11ShaderResourceView *empty=nullptr;
        auto sample=[&](const char *name,UINT stage,DXGI_FORMAT format,const UINT *data,auto compare) {
            auto b=make_buffer(d,data,16,D3D11_BIND_SHADER_RESOURCE);
            auto srv=view(d,b,format,0,1);
            if (b) b->Release();
            const UINT required=D3D11_FORMAT_SUPPORT_BUFFER|D3D11_FORMAT_SUPPORT_SHADER_LOAD;
            UINT flags=0;
            bool ok=vs[stage] && srv && d->CheckFormatSupport(format,&flags)==S_OK && (flags&required)==required;
            if (ok) {
                c->VSSetShaderResources(125+stage,1,&srv);
                ok=draw(stage,pass,compare);
                c->VSSetShaderResources(125+stage,1,&empty);
            }
            if (srv) srv->Release();
            char label[48]="tb_";
            UINT i=3;
            while (name[i]) { label[i]=name[i]; ++i; }
            label[i]=0;
            check(label,ok);
        };
        for (const auto &s:vertex_formats::samples) {
            sample(s.name,0,s.format,s.data,[&](const UINT *p) {
                auto v=(const float *)p;
                for (int i=0;i<4;++i) {
                    float delta=v[i]-s.value[i];
                    if (!(delta>=-1e-7f && delta<=1e-7f)) return false;
                }
                return p[4]==0 && p[5]==0 && p[6]==0 && v[7]==(s.alpha?0:1);
            });
        }
        for (const auto &s:integer_inputs::samples) {
            UINT stage=s.shader==&integer_inputs::int4Input?1:2;
            sample(s.name,stage,s.format,integer_inputs::data,[&](const UINT *p) {
                for (int i=0;i<4;++i) if (s.expected[i]!=p[i]) return false;
                return !p[4] && !p[5] && !p[6] && p[7]==(s.hasAlpha?0:1);
            });
        }
        if (gs && vs[0] && pairs) {
            c->GSSetShaderResources(126,1,&pairs);
            check("tb_gs_swizzle",draw(0,gs,[](const UINT *p) {
                const UINT expected[]={7,0xfffffff0,1,0,8,32,1,0,0,0,1,0};
                for (int i=0;i<12;++i) if (p[i]!=expected[i]) return false;
                return true;
            }));
            c->GSSetShaderResources(126,1,&empty);
        }
        c->GSSetShader(nullptr,nullptr,0);
    }
    if (pass) pass->Release();
    if (gs) gs->Release();
    if (read) read->Release();
    if (output) output->Release();
    for (auto v:vs) if (v) v->Release();
}

template<class Begin,class Pixels>
static void draws(ID3D11Device *d,ID3D11DeviceContext *c,Begin begin,Pixels pixels) {
    ID3D11VertexShader *vs=nullptr;
    ID3D11InputLayout *layout=nullptr;
    ID3D11PixelShader *old=nullptr,*ps=nullptr;
    c->VSGetShader(&vs,nullptr,nullptr);
    c->IAGetInputLayout(&layout);
    c->PSGetShader(&old,nullptr,nullptr);
    const BYTE levels[16]={99,64,128,99};
    const short pairs[]={99,99,-16,7,32,8,99,99};
    const BYTE ids[16]={99,0,1,1,0,1,0,0,1,99};
    const UINT bind=D3D11_BIND_SHADER_RESOURCE;
    auto values=make_buffer(d,levels,sizeof(levels),bind|D3D11_BIND_STREAM_OUTPUT);
    auto signedData=make_buffer(d,pairs,sizeof(pairs),bind);
    D3D11_BUFFER_DESC b={sizeof(ids),D3D11_USAGE_DEFAULT,bind|D3D11_BIND_UNORDERED_ACCESS,
                         0,D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS};
    D3D11_SUBRESOURCE_DATA init={ids};
    ID3D11Buffer *indices=nullptr;
    check("tb_raw_buffer",d->CreateBuffer(&b,&init,&indices)==S_OK && indices);
    ID3D11ShaderResourceView *src[]={
        view(d,values,DXGI_FORMAT_R8_UNORM,1,2),view(d,signedData,DXGI_FORMAT_R16G16_SINT,1,2),
        view(d,indices,DXGI_FORMAT_R8_UINT,1,8),
    };
    if (signedData) {
        D3D11_SHADER_RESOURCE_VIEW_DESC desc={DXGI_FORMAT_R16G16_SINT,D3D11_SRV_DIMENSION_BUFFER};
        auto validate=[&](UINT first,UINT count) {
            desc.Buffer.FirstElement=first;
            desc.Buffer.NumElements=count;
            return d->CreateShaderResourceView(signedData,&desc,nullptr);
        };
        check("tb_validate",validate(1,3)==S_FALSE);
        check("tb_overrun",validate(1,4)==E_INVALIDARG);
        check("tb_overflow",validate(2,~0u-1)==E_INVALIDARG);
        signedData->Release();
    }
    capture(d,c,src[1]);
    c->IASetInputLayout(layout);
    c->VSSetShader(vs,nullptr,0);
    check("tb_pixel",d->CreatePixelShader(tbPixel40_code,sizeof(tbPixel40_code),nullptr,&ps)==S_OK && ps);
    if (check("tb_ready",ps && src[0] && src[1] && src[2])) {
        ID3D11ShaderResourceView *empty[3]={};
        auto bound=[&](UINT slot,ID3D11ShaderResourceView *want) {
            ID3D11ShaderResourceView *got=nullptr;
            c->PSGetShaderResources(slot,1,&got);
            bool same=got==want;
            if (got) got->Release();
            return same;
        };
        c->PSSetShader(ps,nullptr,0);
        c->PSSetShaderResources(125,3,src);
        check("tb_bind",bound(125,src[0]) && bound(126,src[1]) && bound(127,src[2]));
        auto quad=[&]() {
            begin(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c->Draw(4,0);
        };
        quad();
        pixels("tb_dependent",[&](int x,int y) {
            if (x<2 || x>=10 || y<2 || y>=10) return -1;
            return ids[x-1]?160:48;
        });
        UINT zero=0;
        c->SOSetTargets(1,&values,&zero);
        check("tb_so_evict",bound(125,nullptr) && bound(126,src[1]));
        c->PSSetShaderResources(125,1,src);
        check("tb_so_block",bound(125,nullptr));
        c->SOSetTargets(0,nullptr,nullptr);
        c->PSSetShaderResources(125,1,src);
        D3D11_UNORDERED_ACCESS_VIEW_DESC desc={DXGI_FORMAT_R32_TYPELESS,D3D11_UAV_DIMENSION_BUFFER};
        desc.Buffer={0,4,D3D11_BUFFER_UAV_FLAG_RAW};
        ID3D11UnorderedAccessView *uav=nullptr,*off=nullptr;
        if (check("tb_uav",d->CreateUnorderedAccessView(indices,&desc,&uav)==S_OK && uav)) {
            c->CSSetUnorderedAccessViews(0,1,&uav,nullptr);
            check("tb_uav_evict",bound(127,nullptr) && bound(125,src[0]));
            c->PSSetShaderResources(127,1,&src[2]);
            check("tb_uav_block",bound(127,nullptr));
            c->CSSetUnorderedAccessViews(0,1,&off,nullptr);
            uav->Release();
        }
        quad();
        pixels("tb_null",[](int x,int y) {
            return x>=2 && x<10 && y>=2 && y<10 ? 48 : -1;
        });
        c->PSSetShaderResources(125,3,empty);
    }
    c->PSSetShader(old,nullptr,0);
    for (auto v:src) if (v) v->Release();
    if (values) values->Release();
    if (indices) indices->Release();
    if (layout) layout->Release();
    if (vs) vs->Release();
    if (old) old->Release();
    if (ps) ps->Release();
}
}
