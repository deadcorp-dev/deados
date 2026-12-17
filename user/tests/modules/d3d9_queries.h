// HAL queries can initially report S_FALSE. Only compare completed work.
static bool finish_query(IDirect3DQuery9 *q, void *data, DWORD size) {
    for (unsigned attempt=0;attempt<2000;attempt++) {
        HRESULT hr=q->GetData(data,size,D3DGETDATA_FLUSH);
        if (hr!=S_FALSE) return hr==S_OK;
        Sleep(1);
    }
    return false;
}

static int event_checks(IDirect3DDevice9 *d) {
    IDirect3DQuery9 *q=nullptr, *again=nullptr;
    TEST(250,d->CreateQuery(D3DQUERYTYPE_EVENT,nullptr)==D3D_OK);
    TEST(251,d->CreateQuery(D3DQUERYTYPE_OCCLUSION,nullptr)==D3D_OK);
    TEST(252,d->CreateQuery(D3DQUERYTYPE_EVENT,&q)==D3D_OK && q);
    TEST(253,q->GetType()==D3DQUERYTYPE_EVENT && q->GetDataSize()==sizeof(BOOL));
    TEST(254,q->QueryInterface(IID_PPV_ARGS(&again))==S_OK && again==q);
    again->Release();
    IDirect3DDevice9 *owner=nullptr;
    TEST(255,q->GetDevice(&owner)==D3D_OK && owner==d);
    owner->Release();
    IDirect3DResource9 *wrong=nullptr;
    TEST(256,q->QueryInterface(IID_PPV_ARGS(&wrong))==E_NOINTERFACE && !wrong);
    TEST(257,q->GetData(nullptr,0,0)==S_OK);
    TEST(258,q->Issue(D3DISSUE_END)==D3D_OK && finish_query(q,nullptr,0));
    BOOL data[2]={FALSE,123};
    TEST(259,q->GetData(data,sizeof(BOOL),0)==S_OK && data[0]==TRUE && data[1]==123);
    data[0]=FALSE;
    TEST(260,q->Issue(D3DISSUE_END)==D3D_OK && finish_query(q,data,4) && data[0]==TRUE);
    DWORD partial=0x5a5a1234;
    TEST(294,q->GetData(&partial,2,0)==D3D_OK && partial==0x5a5a0001);
    TEST(261,q->Release()==0);
    TEST(262,d->CreateQuery(D3DQUERYTYPE_CACHEUTILIZATION,nullptr)==D3DERR_NOTAVAILABLE);
    return 0;
}

// Bracket a real draw with two timestamp samples. Device ticks use
// the measured counter frequency. Their absolute values are private.
struct NineClock {
    IDirect3DQuery9 *first, *last, *range, *rate;
    int start(IDirect3DDevice9 *d) {
        TEST(263,d->CreateQuery(D3DQUERYTYPE_TIMESTAMP,&first)==D3D_OK && first &&
                 d->CreateQuery(D3DQUERYTYPE_TIMESTAMP,&last)==D3D_OK && last);
        TEST(264,d->CreateQuery(D3DQUERYTYPE_TIMESTAMPDISJOINT,&range)==D3D_OK && range &&
                 d->CreateQuery(D3DQUERYTYPE_TIMESTAMPFREQ,&rate)==D3D_OK && rate);
        TEST(265,first->GetType()==D3DQUERYTYPE_TIMESTAMP && first->GetDataSize()==8 &&
                 range->GetDataSize()==4 && rate->GetDataSize()==8);
        TEST(266,range->Issue(D3DISSUE_BEGIN)==D3D_OK && rate->Issue(D3DISSUE_END)==D3D_OK &&
                 first->Issue(D3DISSUE_END)==D3D_OK);
        return 0;
    }
    int stop() {
        TEST(267,last->Issue(D3DISSUE_END)==D3D_OK && range->Issue(D3DISSUE_END)==D3D_OK);
        return 0;
    }
    int read() {
        BOOL changed=TRUE;
        UINT64 a=0,b=0,hz=0,repeat=0;
        TEST(268,finish_query(range,&changed,4) && !changed);
        TEST(269,finish_query(rate,&hz,8) && hz>0);
        TEST(270,finish_query(first,&a,8) && finish_query(last,&b,8) && b>a);
        TEST(271,first->GetData(&repeat,8,0)==S_OK && repeat==a);
        first->Release();
        last->Release();
        range->Release();
        rate->Release();
        return 0;
    }
};
