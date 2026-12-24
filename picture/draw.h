// ---------------------------------------------------------------- drawing surface (0xAARRGGBB, colour multiplied by alpha)
static int PW = 0, PH = 0;
static float ol = 0.5f, ox = 0, oy = 0; // ol: unit -> pixel · (ox,oy): place of the core in the window
static inline float kalinlik(float o) {
  return o <= 1 ? o : sqrtf(o);
} // thickness of lines and dots: grows with the scale up to 1, then more slowly (when looking closer the lines do not swell, the gaps open)
static uint32_t* piksel = nullptr;
static std::vector<uint32_t> sabit;
static std::vector<RECT> kirli, onceki;
static inline float X(float x) { return (float)(x - GX) * ol + ox; }
static inline float Y(float y) { return (float)(y - GY) * ol + oy; }

static inline void ustune(uint32_t& d, const float* c, float a) {
  if (a <= 0.003f) return;
  if (a > 1) a = 1;
  float k = 1 - a;
  uint32_t v = d;
  d = ((uint32_t)((float)(v >> 24) * k + 255 * a + .5f) << 24) | ((uint32_t)((float)((v >> 16) & 255) * k + c[0] * a + .5f) << 16) |
      ((uint32_t)((float)((v >> 8) & 255) * k + c[1] * a + .5f) << 8) | (uint32_t)((float)(v & 255) * k + c[2] * a + .5f);
}
static inline void isikEkle(uint32_t& d, const float* c, float a) { // additive: light adds up
  if (a <= 0.003f) return;
  if (a > 1) a = 1;
  uint32_t v = d;
  float da = (float)(v >> 24), na = da + (255 - da) * a;
  float r = std::min(na, (float)((v >> 16) & 255) + c[0] * a), g = std::min(na, (float)((v >> 8) & 255) + c[1] * a),
        b = std::min(na, (float)(v & 255) + c[2] * a);
  d = ((uint32_t)(na + .5f) << 24) | ((uint32_t)(r + .5f) << 16) | ((uint32_t)(g + .5f) << 8) | (uint32_t)(b + .5f);
}
static void kirlet(float x, float y, float r) {
  RECT k{std::max(0, (int)floorf(x - r) - 1), std::max(0, (int)floorf(y - r) - 1), std::min(PW, (int)ceilf(x + r) + 2),
         std::min(PH, (int)ceilf(y + r) + 2)};
  if (k.right > k.left && k.bottom > k.top) kirli.push_back(k);
}
// a spot that changes from the middle outwards. f(t, c): t 0 middle .. 1 edge; c = {red, green, blue, alpha}
template <class F> static void radyal(uint32_t* b, float cx, float cy, float r, bool ekle, F f) {
  int x0 = std::max(0, (int)floorf(cx - r)), x1 = std::min(PW - 1, (int)ceilf(cx + r)), y0 = std::max(0, (int)floorf(cy - r)),
      y1 = std::min(PH - 1, (int)ceilf(cy + r));
  float r2 = r * r, c[4];
  for (int y = y0; y <= y1; y++)
    for (int x = x0; x <= x1; x++) {
      float dx = x + .5f - cx, dy = y + .5f - cy, d2 = dx * dx + dy * dy;
      if (d2 >= r2) continue;
      f(sqrtf(d2) / r, c);
      if (ekle) isikEkle(b[(size_t)y * PW + x], c, c[3]);
      else ustune(b[(size_t)y * PW + x], c, c[3]);
    }
}
static void daire(uint32_t* b, float cx, float cy, float r, const float* renk, float a) { // filled circle with a smooth edge
  float rr = r + .5f;
  radyal(b, cx, cy, rr, false, [&](float t, float* c) {
    c[0] = renk[0];
    c[1] = renk[1];
    c[2] = renk[2];
    c[3] = a * std::min(1.f, rr - t * rr);
  });
}
static void isik(uint32_t* b, float cx, float cy, float r, const float* renk, float a, float us) { // soft spot of light
  radyal(b, cx, cy, r, true, [&](float t, float* c) {
    c[0] = renk[0];
    c[1] = renk[1];
    c[2] = renk[2];
    c[3] = a * powf(1 - t, us);
  });
}

// ---- the still layer: drawn into a target (apart from the surface, so in the background too). Split into bands of rows and drawn on several cores;
// the order for each pixel stays the same, so the result equals that of one core. Each branch is drawn in one piece (no seams); the colour changes along it.
struct Hedef {
  int w = 0, h = 0;
  float ol = 1, ox = 0, oy = 0;
  std::vector<uint32_t> px;
  std::vector<float> kap, par;
};
struct Bant {
  int y0, y1;
  std::vector<int> dok;
}; // rows [y0, y1) · dok: the pixels touched in this branch
static void hParca(Hedef& H, Bant& B, float x0, float y0, float x1, float y1, float hw, float t0, float t1) {
  float dx = x1 - x0, dy = y1 - y0, L2 = dx * dx + dy * dy, ters = L2 > 1e-9f ? 1 / L2 : 0, pay = hw + 1;
  if (std::max(x0, x1) < -pay - 1 || std::min(x0, x1) > H.w + pay + 1 || std::max(y0, y1) < B.y0 - pay - 1 || std::min(y0, y1) > B.y1 + pay + 1)
    return; // what lies outside the visible part (and this band) is skipped
  auto dene = [&](int x, int y) {
    float px = x + .5f - x0, py = y + .5f - y0, t = std::clamp((px * dx + py * dy) * ters, 0.f, 1.f), ex = px - t * dx, ey = py - t * dy,
          d = sqrtf(ex * ex + ey * ey);
    float c = std::min(hw, d + .5f) - std::max(-hw, d - .5f);
    if (c <= 0) return;
    size_t i = (size_t)y * H.w + x;
    if (c > H.kap[i]) {
      if (H.kap[i] == 0) B.dok.push_back((int)i);
      H.kap[i] = c;
      H.par[i] = t0 + (t1 - t0) * t;
    }
  };
  if (fabsf(dx) >= fabsf(dy)) {
    float e = dx != 0 ? dy / dx : 0, ext = pay * sqrtf(1 + e * e), xa = std::min(x0, x1), xb = std::max(x0, x1), sol = std::max(0.f, xa - pay),
          sag = std::min((float)H.w - 1, xb + pay);
    if (fabsf(e) > 1e-5f) {
      float a = x0 + (B.y0 - ext - 1 - y0) / e, b = x0 + (B.y1 + ext + 1 - y0) / e;
      if (a > b) std::swap(a, b);
      sol = std::max(sol, a - pay - 1);
      sag = std::min(sag, b + pay + 1);
    } // the range in which the line crosses this band
    for (int x = (int)floorf(sol), xs = (int)floorf(sag); x <= xs; x++) {
      float yc = y0 + (std::clamp(x + .5f, xa, xb) - x0) * e;
      for (int y = std::max(B.y0, (int)floorf(yc - ext)), ys = std::min(B.y1 - 1, (int)floorf(yc + ext)); y <= ys; y++) dene(x, y);
    }
  } else {
    float e = dx / dy, ext = pay * sqrtf(1 + e * e), ya = std::min(y0, y1), yb = std::max(y0, y1);
    for (int y = std::max(B.y0, (int)floorf(ya - pay)), ys = std::min(B.y1 - 1, (int)floorf(yb + pay)); y <= ys; y++) {
      float xc = x0 + (std::clamp(y + .5f, ya, yb) - y0) * e;
      for (int x = (int)floorf(std::max(0.f, xc - ext)), xs = (int)floorf(std::min((float)H.w - 1, xc + ext)); x <= xs; x++) dene(x, y);
    }
  }
}
static void hBas(Hedef& H, Bant& B, const float* c0, float a0, const float* c1, float a1) {
  for (int i : B.dok) {
    float t = H.par[i], c[3] = {c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t};
    ustune(H.px[i], c, (a0 + (a1 - a0) * t) * H.kap[i]);
    H.kap[i] = 0;
  }
  B.dok.clear();
}
static void hDaire(Hedef& H, Bant& B, float cx, float cy, float r, const float* renk, float a) { // filled circle with a smooth edge
  float rr = r + .5f, r2 = rr * rr;
  if (cx + rr < 0 || cx - rr > H.w || cy + rr < B.y0 || cy - rr > B.y1) return;
  int x0 = std::max(0, (int)floorf(cx - rr)), x1 = std::min(H.w - 1, (int)ceilf(cx + rr)), y0 = std::max(B.y0, (int)floorf(cy - rr)),
      y1 = std::min(B.y1 - 1, (int)ceilf(cy + rr));
  for (int y = y0; y <= y1; y++)
    for (int x = x0; x <= x1; x++) {
      float dx = x + .5f - cx, dy = y + .5f - cy, d2 = dx * dx + dy * dy;
      if (d2 >= r2) continue;
      ustune(H.px[(size_t)y * H.w + x], renk, a * std::min(1.f, rr - sqrtf(d2)));
    }
}
static void hedefCiz(Hedef& H) {
  const size_t n = (size_t)H.w * H.h;
  H.px.assign(n, 0);
  H.kap.assign(n, 0);
  H.par.resize(n);
  const float kk = kalinlik(H.ol), o = H.ol, hx = H.ox, hy = H.oy;
  auto X = [=](float x) { return (float)(x - GX) * o + hx; };
  auto Y = [=](float y) { return (float)(y - GY) * o + hy; };
  // the branches start around the JJ in the middle, each in its own colour
  auto alfaOf = [](float x, float y, int derinlik) {
    return std::min(1.f,
                    190 * (0.25f + 0.75f * std::max(0.f, 1 - (float)hypot(x - GX, (y - GY) * 1.1) / (float)(GW * 0.62))) * (derinlik / 7.f) / 255);
  };
  auto bant = [&](int ya, int yb) {
    Bant B{ya, yb};
    for (auto& d : dallar) {
      size_t m = d.p.size() / 2;
      float x0 = d.p[0], y0 = d.p[1], x1 = d.p[2 * m - 2], y1 = d.p[2 * m - 1];
      float hw = std::max(0.9f, d.kalin * 0.6f) * kk / 2;
      if (d.ust < 0) hParca(H, B, X((float)(GX + (x0 - GX) * KOK)), Y((float)(GY + (y0 - GY) * KOK)), X(x0), Y(y0), hw, 0, 0);
      for (size_t i = 1; i < m; i++)
        hParca(H, B, X(d.p[2 * i - 2]), Y(d.p[2 * i - 1]), X(d.p[2 * i]), Y(d.p[2 * i + 1]), hw, (i - 1) / (float)(m - 1), i / (float)(m - 1));
      hBas(H, B, R4[d.renk], alfaOf(x0, y0, d.derinlik), R4[d.renk], alfaOf(x1, y1, d.derinlik));
    }
    for (auto& b : baglar) {
      const Uc &u = uclar[b.a], &v = uclar[b.b];
      hParca(H, B, X(u.x), Y(u.y), X(v.x), Y(v.y), 1.7f * kk / 2, 0, 1);
      if (!B.dok.empty()) hBas(H, B, R4[u.renk], b.alfa, R4[v.renk], b.alfa);
    }
    for (auto& u : uclar) {
      hDaire(H, B, X(u.x), Y(u.y), u.r * 3 * kk, R4[u.renk], 14 / 255.f);
      hDaire(H, B, X(u.x), Y(u.y), u.r * kk, R4[u.renk], 170 / 255.f);
    }
    for (auto& d : dallar)
      if (d.derinlik >= 4 && d.p.size() >= 4) { // inside: a small knot where branches fork
        size_t m = d.p.size() / 2;
        float x = X(d.p[2 * m - 2]), y = Y(d.p[2 * m - 1]), r = (1.0f + d.derinlik * 0.45f) * kk;
        hDaire(H, B, x, y, r * 2.8f, R4[d.renk], 0.10f);
        hDaire(H, B, x, y, std::max(0.8f, r), R4[d.renk], 0.80f);
      }
  };
  const int is = std::clamp((int)std::thread::hardware_concurrency() - 1, 1, 8), adet = H.h < 96 ? 1 : std::min(H.h / 24, is * 4);
  std::atomic<int> sira{0}; // one core stays free for the screen
  auto calis = [&]() {
    for (int i; (i = sira++) < adet;) bant((int)((long long)H.h * i / adet), (int)((long long)H.h * (i + 1) / adet));
  };
  std::vector<std::thread> t;
  for (int i = 1; i < is && i < adet; i++) t.emplace_back(calis);
  calis();
  for (auto& x : t) x.join();
  std::vector<float>().swap(H.kap);
  std::vector<float>().swap(H.par);
}
static bool demo = false; // --demo: the events are made up
// Every small piece of memory is wiped when it is freed, so that password and 24 words do not stay in temporary copies of strings. Large pieces (images) are not.
void* operator new(size_t n) {
  for (;;) {
    if (void* p = malloc(n ? n : 1)) return p;
    if (auto h = std::get_new_handler()) h();
    else throw std::bad_alloc();
  }
}
void operator delete(void* p) noexcept {
  if (!p) return;
  SecureZeroMemory(p, _msize(p)); // of any size: a password can stand in a long text
  free(p);
}
void operator delete(void* p, size_t) noexcept { ::operator delete(p); }
// The whole object, not only what is in it now: a short text stands in the object itself, and what was there before a shorter one is still behind it
template <class T>
static void sil(T& x) {
  x.resize(x.capacity());
  SecureZeroMemory(&x[0], x.size() * sizeof x[0]);
  x.clear();
}
// Whatever holds a password, the 24 words, or a record with one of them in it gets one of these in the next line: it is wiped on every way out. texts.py looks for it
template <class T>
struct Silen {
  T& s;
  explicit Silen(T& x) : s(x) {}
  ~Silen() { sil(s); }
  Silen(const Silen&) = delete;
};
struct SilenDizi { // the same for a field of letters
  wchar_t* p;
  size_t n;
  template <size_t N>
  explicit SilenDizi(wchar_t (&a)[N]) : p(a), n(N) {}
  ~SilenDizi() { SecureZeroMemory(p, n * sizeof(wchar_t)); }
  SilenDizi(const SilenDizi&) = delete;
};
static std::wstring agKlasor;
static bool denetim = false;
static std::wstring menuYazi(const wchar_t* y) { // in a menu & underlines the next letter and a tab moves the rest to the right
  std::wstring w;
  for (; *y; y++) w += *y == L'\t' ? L" " : *y == L'&' ? L"&&" : std::wstring(1, *y);
  return w;
}
static void menuEkle(HMENU m, UINT nasil, UINT_PTR no, const wchar_t* y) { AppendMenuW(m, nasil, no, y ? menuYazi(y).c_str() : nullptr); }
