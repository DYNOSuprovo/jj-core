// ---- waves: the middle of the shape stands still, towards the tips it sways lightly.
// The still layer is not drawn again; the place each pixel is read from is shifted a little over time (zero in the middle, most at the tips).
static bool dalga = true;
struct DalgaPx {
  uint16_t x, f1, f2;
  float gx, gy;
};
static std::vector<DalgaPx> dalgaPx;
static std::vector<uint32_t> dalgaSatir, dalgaYuzey;
static float SINUS[1024], dalgaT = 0;
static int dalgaO1 = 0, dalgaO2 = 0, dalgaKare = 0;
static const float DALGA_GENLIK = 9, DALGA_IC = 140, DALGA_DIS = 820, IKI_PI = 6.2831853f; // amplitude and radii in units
static inline float dalgaGenlik(float r) {
  float k = std::clamp((r - DALGA_IC) / (DALGA_DIS - DALGA_IC), 0.f, 1.f);
  return DALGA_GENLIK * k * k * (3 - 2 * k);
}
static void dalgaKur() {
  for (int i = 0; i < 1024; i++) SINUS[i] = sinf(i * IKI_PI / 1024);
  dalgaPx.clear();
  dalgaSatir.assign((size_t)PH + 1, 0);
  dalgaYuzey.assign((size_t)PW * PH, 0);
  dalgaKare = 0;
  if (PW < 4 || PH < 4) return;
  const int k = (int)ceilf(DALGA_GENLIK * ol) + 2;
  std::vector<uint8_t> yatay((size_t)PW * PH, 0), aktif((size_t)PW * PH, 0);
  for (int y = 0; y < PH; y++) { // the surroundings of filled pixels are handled too (the shape can move there)
    int say = 0;
    for (int x = 0; x < PW; x++) {
      if (sabit[(size_t)y * PW + x] >> 24) say = k + 1;
      if (say) {
        yatay[(size_t)y * PW + x] = 1;
        say--;
      }
    }
    say = 0;
    for (int x = PW - 1; x >= 0; x--) {
      if (sabit[(size_t)y * PW + x] >> 24) say = k + 1;
      if (say) {
        yatay[(size_t)y * PW + x] = 1;
        say--;
      }
    }
  }
  for (int x = 0; x < PW; x++) {
    int say = 0;
    for (int y = 0; y < PH; y++) {
      if (yatay[(size_t)y * PW + x]) say = k + 1;
      if (say) {
        aktif[(size_t)y * PW + x] = 1;
        say--;
      }
    }
    say = 0;
    for (int y = PH - 1; y >= 0; y--) {
      if (yatay[(size_t)y * PW + x]) say = k + 1;
      if (say) {
        aktif[(size_t)y * PW + x] = 1;
        say--;
      }
    }
  }
  auto faz = [](float f) {
    int i = (int)floorf(f * 1024 / IKI_PI);
    return (uint16_t)(((i % 1024) + 1024) % 1024);
  };
  for (int y = 0; y < PH; y++) {
    dalgaSatir[y] = (uint32_t)dalgaPx.size();
    if (y == 0 || y >= PH - 1) continue;
    for (int x = 1; x < PW - 1; x++)
      if (aktif[(size_t)y * PW + x]) {
        float dx = x - ox, dy = y - oy, rp = sqrtf(dx * dx + dy * dy), r = rp / ol, g = rp > 0.5f ? dalgaGenlik(r) * ol : 0, a = atan2f(dy, dx);
        dalgaPx.push_back(
            {(uint16_t)x, faz(3 * a + 0.004f * r), faz(2 * a - 0.006f * r + 1.3f), rp > 0.5f ? g * -dy / rp : 0, rp > 0.5f ? g * dx / rp : 0});
      }
  }
  dalgaSatir[PH] = (uint32_t)dalgaPx.size();
}
static inline uint32_t ikiDogrusal(const uint32_t* s, uint32_t wx, uint32_t wy) { // weighted mean of four neighbouring pixels
  uint32_t a = s[0], b = s[1], c = s[PW], e = s[PW + 1];
  if (!(a | b | c | e)) return 0;
  uint32_t ux = 256 - wx, uy = 256 - wy;
  uint32_t rb1 = (((a & 0xFF00FF) * ux + (b & 0xFF00FF) * wx) >> 8) & 0xFF00FF,
           ag1 = ((((a >> 8) & 0xFF00FF) * ux + ((b >> 8) & 0xFF00FF) * wx) >> 8) & 0xFF00FF;
  uint32_t rb2 = (((c & 0xFF00FF) * ux + (e & 0xFF00FF) * wx) >> 8) & 0xFF00FF,
           ag2 = ((((c >> 8) & 0xFF00FF) * ux + ((e >> 8) & 0xFF00FF) * wx) >> 8) & 0xFF00FF;
  return (((rb1 * uy + rb2 * wy) >> 8) & 0xFF00FF) | ((((ag1 * uy + ag2 * wy) >> 8) & 0xFF00FF) << 8);
}
static void dalgaUygula(double simdi) {
  dalgaT = (float)(simdi / 1000);
  if (dalgaKare++ % 2 == 0) { // the swaying is slow: the shifted layer is renewed every second frame
    dalgaO1 = (int)(dalgaT * 0.55f * 1024 / IKI_PI);
    dalgaO2 = (int)(dalgaT * 0.37f * 1024 / IKI_PI);
    memset(dalgaYuzey.data(), 0, dalgaYuzey.size() * 4);
    const uint32_t* s = sabit.data();
    for (int y = 0; y < PH; y++)
      for (uint32_t k = dalgaSatir[y]; k < dalgaSatir[y + 1]; k++) {
        const DalgaPx& p = dalgaPx[k];
        float s1 = SINUS[(p.f1 + dalgaO1) & 1023], s2 = SINUS[(p.f2 + dalgaO2) & 1023] * 0.5f;
        int fx = (int)((p.x + p.gx * s1 + p.gy * s2) * 256), fy = (int)((y + p.gy * s1 - p.gx * s2) * 256), ix = fx >> 8, iy = fy >> 8;
        if ((unsigned)ix >= (unsigned)(PW - 1) || (unsigned)iy >= (unsigned)(PH - 1)) continue;
        dalgaYuzey[(size_t)y * PW + p.x] = ikiDogrusal(s + (size_t)iy * PW + ix, fx & 255, fy & 255);
      }
  }
  memcpy(piksel, dalgaYuzey.data(), dalgaYuzey.size() * 4);
}
static void kaydir(float& x, float& y) { // where a point of the still layer is in the swaying image (so that parts do not leave their branches)
  float dx = x - ox, dy = y - oy, rp = sqrtf(dx * dx + dy * dy);
  if (rp < 1) return;
  float r = rp / ol, g = dalgaGenlik(r) * ol;
  if (g <= 0) return;
  float a = atan2f(dy, dx), s1 = sinf(3 * a + 0.004f * r + dalgaO1 * IKI_PI / 1024),
        s2 = 0.5f * sinf(2 * a - 0.006f * r + 1.3f + dalgaO2 * IKI_PI / 1024), tx = -dy / rp, ty = dx / rp;
  x -= g * (tx * s1 + ty * s2);
  y -= g * (ty * s1 - tx * s2);
}

// ---------------------------------------------------------------- the JJ logo (inside the exe), in steps so that it stays smooth when small
struct Kademe {
  int w, h;
  std::vector<uint32_t> p;
};
static std::vector<Kademe> logo;
static void logoYukle(HINSTANCE h) {
  HRSRC r = FindResourceW(h, MAKEINTRESOURCEW(1), RT_RCDATA);
  if (!r) return;
  IStream* s = SHCreateMemStream((const BYTE*)LockResource(LoadResource(h, r)), SizeofResource(h, r));
  if (!s) return;
  Gdiplus::Bitmap* b = Gdiplus::Bitmap::FromStream(s);
  if (b && b->GetLastStatus() == Gdiplus::Ok) {
    Kademe k{(int)b->GetWidth(), (int)b->GetHeight()};
    Gdiplus::BitmapData d;
    Gdiplus::Rect rc(0, 0, k.w, k.h);
    if (b->LockBits(&rc, Gdiplus::ImageLockModeRead, PixelFormat32bppPARGB, &d) == Gdiplus::Ok) {
      k.p.resize((size_t)k.w * k.h);
      for (int y = 0; y < k.h; y++) memcpy(&k.p[(size_t)y * k.w], (BYTE*)d.Scan0 + (size_t)y * d.Stride, (size_t)k.w * 4);
      b->UnlockBits(&d);
      logo.push_back(std::move(k));
    }
  }
  delete b;
  s->Release();
  while (!logo.empty() && logo.back().w >= 32 && logo.back().h >= 12) {
    const Kademe& u = logo.back();
    Kademe k{u.w / 2, u.h / 2};
    k.p.resize((size_t)k.w * k.h);
    for (int y = 0; y < k.h; y++)
      for (int x = 0; x < k.w; x++) {
        uint32_t t[4] = {u.p[(size_t)(2 * y) * u.w + 2 * x], u.p[(size_t)(2 * y) * u.w + 2 * x + 1], u.p[(size_t)(2 * y + 1) * u.w + 2 * x],
                         u.p[(size_t)(2 * y + 1) * u.w + 2 * x + 1]},
                 v = 0;
        for (int ks = 0; ks < 32; ks += 8)
          v |= ((((t[0] >> ks) & 255) + ((t[1] >> ks) & 255) + ((t[2] >> ks) & 255) + ((t[3] >> ks) & 255) + 2) / 4) << ks;
        k.p[(size_t)y * k.w + x] = v;
      }
    logo.push_back(std::move(k));
  }
}
// if a shadow is given that colour is used instead of the logo's own (the soft shadow below)
static void logoCiz(float cx, float cy, float gen, float yuk, float aci, float alfa, const float* golge, int bulanik) {
  if (logo.empty()) return;
  int s = 0;
  while (s + 1 < (int)logo.size() && logo[s + 1].w >= gen) s++;
  s = std::min((int)logo.size() - 1, s + bulanik);
  const Kademe& m = logo[s];
  float co = cosf(aci), si = sinf(aci), yr = 0.5f * sqrtf(gen * gen + yuk * yuk) + 2;
  int x0 = std::max(0, (int)floorf(cx - yr)), x1 = std::min(PW - 1, (int)ceilf(cx + yr)), y0 = std::max(0, (int)floorf(cy - yr)),
      y1 = std::min(PH - 1, (int)ceilf(cy + yr));
  auto al = [&](int x, int y) -> uint32_t { return (unsigned)x < (unsigned)m.w && (unsigned)y < (unsigned)m.h ? m.p[(size_t)y * m.w + x] : 0u; };
  for (int y = y0; y <= y1; y++)
    for (int x = x0; x <= x1; x++) {
      float dx = x + .5f - cx, dy = y + .5f - cy, fx = ((dx * co + dy * si) / gen + .5f) * m.w - .5f,
            fy = ((-dx * si + dy * co) / yuk + .5f) * m.h - .5f;
      if (fx <= -1 || fy <= -1 || fx >= m.w || fy >= m.h) continue;
      int ix = (int)floorf(fx), iy = (int)floorf(fy);
      float ax = fx - ix, ay = fy - iy, w[4] = {(1 - ax) * (1 - ay), ax * (1 - ay), (1 - ax) * ay, ax * ay}, k[4] = {0, 0, 0, 0};
      uint32_t t[4] = {al(ix, iy), al(ix + 1, iy), al(ix, iy + 1), al(ix + 1, iy + 1)};
      for (int q = 0; q < 4; q++) {
        k[0] += w[q] * ((t[q] >> 16) & 255);
        k[1] += w[q] * ((t[q] >> 8) & 255);
        k[2] += w[q] * (t[q] & 255);
        k[3] += w[q] * (t[q] >> 24);
      }
      float a = k[3] / 255 * alfa;
      if (a <= 0.004f) continue;
      uint32_t& d = piksel[(size_t)y * PW + x];
      uint32_t v = d;
      float kal = 1 - a;
      float r = golge ? golge[0] * a : k[0] * alfa, g = golge ? golge[1] * a : k[1] * alfa, b = golge ? golge[2] * a : k[2] * alfa;
      d = ((uint32_t)((float)(v >> 24) * kal + 255 * a + .5f) << 24) | ((uint32_t)((float)((v >> 16) & 255) * kal + r + .5f) << 16) |
          ((uint32_t)((float)((v >> 8) & 255) * kal + g + .5f) << 8) | (uint32_t)((float)(v & 255) * kal + b + .5f);
    }
}
