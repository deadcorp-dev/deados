// Use SDK interfaces and the same result buffers on WARP and in the guest.
static_assert(sizeof(D3D11_QUERY_DESC)==8 && offsetof(D3D11_QUERY_DESC,MiscFlags)==4);
static_assert(sizeof(D3D10_QUERY_DESC)==8 && offsetof(D3D10_QUERY_DESC,MiscFlags)==4);
static_assert(sizeof(D3D11_QUERY_DATA_SO_STATISTICS)==16 &&
              offsetof(D3D11_QUERY_DATA_SO_STATISTICS,PrimitivesStorageNeeded)==8);
static_assert(sizeof(D3D10_QUERY_DATA_SO_STATISTICS)==16 &&
              offsetof(D3D10_QUERY_DATA_SO_STATISTICS,PrimitivesStorageNeeded)==8);

static_assert(sizeof(D3D10_QUERY_DATA_TIMESTAMP_DISJOINT)==16 &&
              offsetof(D3D10_QUERY_DATA_TIMESTAMP_DISJOINT,Disjoint)==8);
static_assert(sizeof(D3D11_QUERY_DATA_TIMESTAMP_DISJOINT)==16 &&
              offsetof(D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,Disjoint)==8);

namespace queries {
template<class Poll> static bool ready(Poll poll) {
    for (UINT i=0;i<2000;i++) {
        HRESULT hr=poll();
        if (hr!=S_FALSE) return hr==S_OK;
        Sleep(1);
    }
    return false;
}

static bool wait(ID3D11DeviceContext *c, ID3D11Query *q, void *data, UINT size) {
    return ready([&]{return c->GetData(q,data,size,0);});
}

// Bind the exact SDK interfaces for each API. Neither the absolute
// timestamp nor the frequency needs to agree across renderers.
template<class T> constexpr bool eleven=false;
template<> constexpr bool eleven<ID3D11Query> = true;

template<class Query, class Desc, class Range, class Device, class Draw>
static void timed(Device *d, ID3D11DeviceContext *c, Desc tick, Desc span, Draw draw) {
    Query *a=nullptr, *b=nullptr, *interval=nullptr;
    auto end=[&](Query *q) {
        if constexpr (eleven<Query>) c->End(q);
        else q->End();
    };
    auto get=[&](Query *q, void *data, UINT size, UINT flags) {
        if constexpr (eleven<Query>) return c->GetData(q,data,size,flags);
        else return q->GetData(data,size,flags);
    };
    if (check("clock_create",d->CreateQuery(&tick,&a)==S_OK && a &&
              d->CreateQuery(&tick,&b)==S_OK && b &&
              d->CreateQuery(&span,&interval)==S_OK && interval)) {
        Desc desc={};
        interval->GetDesc(&desc);
        check("clock_desc",desc.Query==span.Query && !desc.MiscFlags &&
              a->GetDataSize()==8 && b->GetDataSize()==8 && interval->GetDataSize()==sizeof(Range));
        if constexpr (eleven<Query>) c->Begin(interval);
        else interval->Begin();
        end(a);
        draw();
        end(b);
        end(interval);
        struct { Range result; UINT64 guard; } info={{},0x77114488};
        check("clock_interval",ready([&]{return get(interval,&info.result,sizeof(Range),0);}) &&
              !info.result.Disjoint && info.result.Frequency && info.guard==0x77114488);
        UINT64 start=0,stop=0,again=0;
        check("clock_order",ready([&]{return get(a,&start,8,0);}) &&
              ready([&]{return get(b,&stop,8,0);}) && stop>start);
        check("clock_repeat",get(a,&again,8,1)==S_OK && again==start);
    } else draw();
    if (interval) interval->Release();
    if (b) b->Release();
    if (a) a->Release();
}

static void events(ID3D11Device *d, ID3D11DeviceContext *c) {
    D3D11_QUERY_DESC desc={D3D11_QUERY_EVENT};
    ID3D11Query *q=nullptr;
    ID3D11Predicate *p=nullptr;
    check("query_validate",d->CreateQuery(&desc,nullptr)==S_FALSE);
    check("query_not_predicate",d->CreatePredicate(&desc,&p)==E_INVALIDARG && !p);
    desc.MiscFlags=1;
    check("query_bad_flags",d->CreateQuery(&desc,&q)==E_INVALIDARG && !q);
    desc={D3D11_QUERY_SO_STATISTICS_STREAM0};
    check("query_level10",d->CreateQuery(&desc,&q)==E_INVALIDARG && !q);
    desc={D3D11_QUERY_OCCLUSION_PREDICATE,D3D11_QUERY_MISC_PREDICATEHINT};
    if (check("query_hint",d->CreateQuery(&desc,&q)==S_OK && q)) {
        check("query_hint_identity",q->QueryInterface(IID_PPV_ARGS(&p))==S_OK && p==q);
        if (p) p->Release();
        c->Begin(q);
        c->End(q);
        BOOL res=123;
        check("query_hint_data",c->GetData(q,&res,4,0)==E_INVALIDARG && res==123);
        q->Release();
    }
    desc={D3D11_QUERY_EVENT};
    if (!check("query_event",d->CreateQuery(&desc,&q)==S_OK && q)) return;
    ID3D11Asynchronous *async=nullptr;
    ID3D11Device *owner=nullptr;
    q->GetDevice(&owner);
    check("query_parent",owner==d);
    if (owner) owner->Release();
    check("query_async",q->QueryInterface(IID_PPV_ARGS(&async))==S_OK && async==q);
    if (async) async->Release();
    p=nullptr;
    check("query_no_predicate",q->QueryInterface(IID_PPV_ARGS(&p))==E_NOINTERFACE && !p);
    D3D11_QUERY_DESC got={D3D11_QUERY_OCCLUSION,1};
    q->GetDesc(&got);
    check("query_descriptor",got.Query==desc.Query && got.MiscFlags==0 && q->GetDataSize()==4);
    BOOL data[2]={123,456};
    check("query_unissued",c->GetData(q,data,4,0)==DXGI_ERROR_INVALID_CALL && data[0]==123);
    c->End(q);
    check("query_poll",wait(c,q,nullptr,0));
    check("query_size",c->GetData(q,data,8,0)==E_INVALIDARG && data[0]==123);
    check("query_flags",c->GetData(q,data,4,2)==E_INVALIDARG && data[0]==123);
    check("query_null",c->GetData(q,nullptr,4,0)==E_INVALIDARG);
    check("query_zero_size",c->GetData(q,data,0,0)==S_OK && data[0]==123);
    check("query_complete",c->GetData(q,data,4,D3D11_ASYNC_GETDATA_DONOTFLUSH)==S_OK &&
          data[0]==TRUE && data[1]==456);
    c->End(q);
    data[0]=FALSE;
    check("query_reissued",wait(c,q,data,4) && data[0]==TRUE);
    q->Release();
}

template<class Draw> static void stream(ID3D11Device *d, ID3D11DeviceContext *c,
                                        Draw emit, UINT written, UINT needed) {
    D3D11_QUERY_DESC stats={D3D11_QUERY_SO_STATISTICS};
    D3D11_QUERY_DESC overflow={D3D11_QUERY_SO_OVERFLOW_PREDICATE};
    ID3D11Query *q=nullptr;
    ID3D11Predicate *p=nullptr;
    if (check("query_so",d->CreateQuery(&stats,&q)==S_OK && q &&
              d->CreatePredicate(&overflow,&p)==S_OK && p)) {
        check("query_so_size",q->GetDataSize()==16 && p->GetDataSize()==4);
        c->Begin(q);
        c->Begin(p);
        emit();
        c->End(p);
        c->End(q);
        D3D11_QUERY_DATA_SO_STATISTICS s={};
        BOOL b=99;
        check("query_so_stats",wait(c,q,&s,sizeof(s)) &&
              s.NumPrimitivesWritten==written && s.PrimitivesStorageNeeded==needed);
        check("query_so_overflow",wait(c,p,&b,sizeof(b)) && b==(written<needed));
    } else emit();
    if (q) q->Release();
    if (p) p->Release();
}
}
