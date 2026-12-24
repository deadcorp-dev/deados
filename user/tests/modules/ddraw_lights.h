// Direct3D 1 through 3 share IDirect3DLight and the viewport list API.
static_assert(sizeof(D3DLIGHT) == 76 && offsetof(D3DLIGHT, dvDirection) == 36);
static_assert(sizeof(D3DLIGHT2) == 80 && offsetof(D3DLIGHT2, dwFlags) == 76);

template<class Api, class View>
static int light_objects(Api *api, View *v) {
    IDirect3DLight *a = nullptr, *b = nullptr, *out = nullptr;
    auto parents = refs(api);
    auto views = refs(v);
    TEST(light_create, api->CreateLight(&a, nullptr) == S_OK && refs(a) == 1 &&
                       api->CreateLight(&b, nullptr) == S_OK && refs(api) == parents);
    TEST(light_query, a->QueryInterface(IID_IDirect3DLight, (void **)&out) == S_OK &&
                      out == a && out->Release() == 1);
    IUnknown *id = nullptr;
    TEST(light_identity, a->QueryInterface(IID_IUnknown, (void **)&id) == S_OK &&
                         id == a && id->Release() == 1);
    D3DLIGHT2 in = {sizeof(in)}, got = {sizeof(got)};
    in.dltType = D3DLIGHT_DIRECTIONAL;
    in.dcvColor.r = 1;
    in.dvDirection.z = 2;
    in.dwFlags = D3DLIGHT_ACTIVE | D3DLIGHT_NO_SPECULAR;
    auto read = reinterpret_cast<D3DLIGHT *>(&got);
    auto write = reinterpret_cast<D3DLIGHT *>(&in);
    got.dcvColor.r = .5f;
    got.dwFlags = 0x1234;
    TEST(light_unset, a->GetLight(read) == S_OK && got.dcvColor.r == .5f && got.dwFlags == 0x1234);
    TEST(light_set, a->SetLight(write) == S_OK && a->GetLight(read) == S_OK &&
                    got.dwSize == sizeof(got) && got.dltType == D3DLIGHT_DIRECTIONAL &&
                    got.dcvColor.r == 1 && got.dvDirection.z == 2 && got.dwFlags == in.dwFlags);
    got.dwSize = in.dwSize = 4;
    TEST(light_short, a->SetLight(write) == E_INVALIDARG && a->GetLight(read) == E_INVALIDARG);
    got.dwSize = in.dwSize = sizeof(in);
    in.dltType = (D3DLIGHTTYPE)0;
    TEST(light_type, a->SetLight(write) == E_INVALIDARG && a->GetLight(read) == S_OK &&
                     got.dltType == D3DLIGHT_DIRECTIONAL && got.dwFlags == in.dwFlags);
    in.dltType = D3DLIGHT_DIRECTIONAL;
    in.dwSize = sizeof(D3DLIGHT);
    got.dwFlags = 0x5678;
    TEST(light_original, b->SetLight(write) == S_OK && b->GetLight(read) == S_OK &&
                         got.dwSize == sizeof(D3DLIGHT) && got.dvDirection.z == 2 && got.dwFlags == 0x5678);
    View *other = nullptr;
    TEST(light_view, api->CreateViewport(&other, nullptr) == S_OK);
    out = a;
    TEST(light_empty, v->NextLight(nullptr, &out, D3DNEXT_HEAD) == S_OK && !out);
    TEST(light_add, v->AddLight(a) == S_OK && refs(a) == 2 && refs(v) == views);
    TEST(light_duplicate, v->AddLight(a) == D3DERR_LIGHTHASVIEWPORT &&
                          other->AddLight(a) == D3DERR_LIGHTHASVIEWPORT && refs(a) == 2);
    TEST(light_foreign, other->DeleteLight(a) == D3DERR_LIGHTNOTINTHISVIEWPORT &&
                        v->NextLight(b, &out, D3DNEXT_NEXT) == D3DERR_LIGHTNOTINTHISVIEWPORT && !out);
    TEST(light_second, v->AddLight(b) == S_OK && b->Release() == 1);
    TEST(light_head, v->NextLight(nullptr, &out, D3DNEXT_HEAD) == S_OK && out == a && out->Release() == 2);
    TEST(light_next, v->NextLight(a, &out, D3DNEXT_NEXT) == S_OK && out == b && out->Release() == 1);
    TEST(light_tail, v->NextLight(nullptr, &out, D3DNEXT_TAIL) == S_OK && out == b);
    TEST(light_end, v->NextLight(b, &out, D3DNEXT_NEXT) == S_OK && !out);
    TEST(light_flags, v->NextLight(a, &out, 0) == E_INVALIDARG && !out);
    TEST(light_remove, v->DeleteLight(b) == S_OK && b->Release() == 0 &&
                       v->DeleteLight(a) == S_OK && refs(a) == 1);
    TEST(light_move, other->AddLight(a) == S_OK && other->Release() == 0 && refs(a) == 1 &&
                     v->AddLight(a) == S_OK && v->DeleteLight(a) == S_OK && a->Release() == 0);
    return 0;
}
