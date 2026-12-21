// The frequency fixture supplies a 32 by 32 viewport at (8,8). Read
// individual samples before resolve to distinguish center and centroid.
namespace centroid {
static void ten(ID3D10Device *d) {
    ID3D10PixelShader *ps=nullptr;
    HRESULT hr=d->CreatePixelShader(centroidColor40_code,sizeof(centroidColor40_code),&ps);
    check("ten_centroid",hr==S_OK && ps);
    if (ps) ps->Release();
    ps=nullptr;
    hr=d->CreatePixelShader(centroidLinear40_code,sizeof(centroidLinear40_code),&ps);
    check("ten_centroid_linear",hr==S_OK && ps);
    if (ps) ps->Release();
}

// Sixteenths of a pixel along the two eight-pixel legs of the triangle.
// For W=2 at the right corner, the normalized weights divide by 256-x.
static UINT color(UINT x,UINT y,bool perspective=false) {
    UINT d=perspective ? 256-x : 128;
    UINT red=(255*x+d/2)/d,green=((perspective ? 510 : 255)*y+d/2)/d;
    return 0xff000000|(red<<16)|(green<<8);
}

struct Shaders {
    ID3D11PixelShader *normal=nullptr,*linear=nullptr,*center=nullptr;
    ID3D11PixelShader *mixed=nullptr,*gradient=nullptr,*mask=nullptr;

    template<class Create> bool init(Create create) {
        bool ok=check("centroid_shader",create(centroidColor40_code,sizeof(centroidColor40_code),&normal));
        ok &= check("centroid_linear",create(centroidLinear40_code,sizeof(centroidLinear40_code),&linear));
        ok &= check("centroid_center",create(pixelLinear40_code,sizeof(pixelLinear40_code),&center));
        ok &= check("centroid_mixed",create(centroidMixed_code,sizeof(centroidMixed_code),&mixed));
        ok &= check("centroid_gradient",create(centroidGradient40_code,sizeof(centroidGradient40_code),&gradient));
        ok &= check("centroid_mask",create(centroidMask_code,sizeof(centroidMask_code),&mask));
        return ok;
    }

    ~Shaders() {
        if (normal) normal->Release();
        if (linear) linear->Release();
        if (center) center->Release();
        if (mixed) mixed->Release();
        if (gradient) gradient->Release();
        if (mask) mask->Release();
    }

    template<class Draw,class Read> void edges(DXGI_SAMPLE_DESC sample,Draw draw,Read read) {
        // At (11,11) all samples are inside. Then enable just the last
        // sample, which selects a different position in each pattern.
        draw(normal);
        check("centroid_full",read(0,color(24,24)));
        UINT last=sample.Count-1;
        draw(normal,0,1u<<last);
        UINT end=sample.Quality ? color(24,24) :
                 sample.Count==2 ? color(20,20) : sample.Count==4 ? color(26,30) :
                 sample.Count==8 ? color(31,17) : color(17,16);
        check("centroid_sparse",read(last,end));
        if (sample.Count!=4 || sample.Quality) return;

        // The diagonal at (13,14) covers indices 0 and 2. Both should
        // receive the color at index 0 until the state mask disables it.
        draw(normal);
        for (UINT i=0;i<4;++i)
            check("centroid_edge",read(i,i%2 ? 0 : color(54,66),13,14));
        draw(normal,0,12);
        check("centroid_skip",read(2,color(50,74),13,14));
        draw(normal,3);
        check("centroid_perspective",read(2,color(54,66,true),13,14));
        draw(linear,3);
        check("centroid_screen",read(2,color(54,66),13,14));
        draw(linear,6);
        check("centroid_clip",read(2,color(54,66),13,14));
        draw(center,3);
        check("centroid_unqualified",read(2,color(56,72),13,14));
        draw(mixed);
        check("centroid_index_zero",read(0,color(54,66),13,14));
        check("centroid_index_two",read(2,color(54,66)|128,13,14));
        draw(mask);
        check("centroid_output_mask",read(2,color(54,66),13,14));
        check("centroid_masked_out",read(0,0,13,14));

        // At x=12.5 the right neighbor is a helper pixel. For a full
        // state mask its input is centered. With bits 1 and 2 enabled
        // it uses sample 1 while the covered pixel uses sample 2.
        draw(gradient,12);
        check("centroid_helper",read(0,0x24242424,12,11));
        draw(gradient,12,6);
        check("centroid_helper_mask",read(2,0x38383838,12,11));
    }
};
}
