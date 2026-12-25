// ---------------------------------------------------------------- colour room: a click on a colour takes the view inside its branches
// No frame and no background: the stage is a transparent layer, only the lines stand there (as in the picture).
// Going in: the area of the clicked colour grows; as it grows a more detailed layer takes over (scale of the picture -> half -> full drawing),
// so coming closer makes it sharper, not blurred. The other colours fade out. On arrival the fields (separate small dark parts) appear.
// While the room is open the real events of that colour (block reward, message, mail, site) run along the branches as light. Going out the view draws back.
static const int ODA_G = 840, ODA_Y = 600;
static const UINT ODA_SAAT = 7, ISIM_SAAT = 4, LISTE_SAAT = 5; // of the passage · of a room: the result of a name waits for other work, the list of names for the next block
static const COLORREF ODA_ALAN = RGB(38, 22, 60), ODA_CIKTI = RGB(24, 13, 42), ODA_YAZI = RGB(245, 239, 225);
struct OdaKat {
  int w, h;
  std::vector<uint32_t> p;
};
struct OdaKutu {
  RECT r;
  int tur;
};
struct OdaEtiket {
  int x, y;
  std::wstring yazi;
};
struct OdaIsik {
  int uc;
  float t, hiz;
}; // kind of box: 0 field · 1 output · 2 explanation
static HWND sahne = nullptr;
static HDC sahneDC = nullptr, odaDC = nullptr;
static HBITMAP sahneBmp = nullptr, odaBmp = nullptr;
static uint32_t* sahnePx = nullptr;
static int sahneW = 0, sahneH = 0, sahneX = 0, sahneY = 0, odaX = 0, odaY = 0, odaW = 0, odaH = 0, odaRW = 0,
           odaRH = 0; // oda: the area of the fields (inside the stage) · RW,RH: size of the picture when it was clicked
static float oJ0x, oJ0y, oS0, oJ1x, oJ1y, oS1, oFx, oFy, oRx, oRy,
    odaQx = 0,
    odaQy =
        0; // J: place of the JJ on the stage · S: unit -> pixel · 0 outside, 1 inside · F: the point that stays in place while growing · R: place of the JJ in the picture · Q: upper left corner of the full drawing (units)
static std::vector<OdaKat> odaKatlar;
static std::vector<uint32_t> odaDiger, odaSecili, odaDuran;
static std::vector<uint8_t> odaMaske;
static bool odaKatVar = false;
static std::mutex odaKilit;
static int odaNesil = 0, odaKareSayisi = 0;
// images of the check build do not use the real desktop: a sample background with a soft gradient instead
static void ornekMasaustu(uint32_t* px, int w, int h) {
  for (int y = 0; y < h; y++)
    for (int x = 0; x < w; x++) {
      float u = (float)x / w, v = (float)y / h, k = 0.5f + 0.5f * sinf(u * 5.1f + v * 3.3f);
      px[(size_t)y * w + x] = 0xFF000000u | ((uint32_t)(40 + 90 * k) << 16) | ((uint32_t)(52 + 80 * v) << 8) | (uint32_t)(78 + 80 * (1 - k));
    }
}
static bool sahneCizgiYalniz = false;
static int denemeKay = 0, denemeSekme = 0, denemeUc = 0, denemeTikla = 0;
#ifdef JJ_DENETIM
// A check build on a computer that somebody uses puts nothing on its screen, whatever started it: no icon, no notice, no picture. The runners say CI=true
static bool kosucu() {
  wchar_t c[8];
  const DWORD n = GetEnvironmentVariableW(L"CI", c, 8);
  return n && n < 8 && !wcscmp(c, L"true");
}
static bool kendiMasasi() { // on a desktop of its own, as clicks.py makes one: nobody sees it
  wchar_t ad[64]{};
  DWORD n = 0;
  return GetUserObjectInformationW(GetThreadDesktop(GetCurrentThreadId()), UOI_NAME, ad, sizeof ad, &n) && _wcsicmp(ad, L"Default");
}
static int gercekSimge = 0; // how often Windows was really asked for something about the icon
#else
static bool kosucu() { return true; }
static bool kendiMasasi() { return true; }
#endif
static bool ekranaAcilir() { return kosucu() || kendiMasasi(); }
static bool tepsiGonder(DWORD ne, NOTIFYICONDATAW* t) {
  if (!denetim && !denemeKay && kosucu()) {
#ifdef JJ_DENETIM
    gercekSimge++;
#endif
    return Shell_NotifyIconW(ne, t) != 0;
  } // the taskbar is that of the user also when the picture is on another desktop
  static bool var = false; // check build: no icon, only what Windows would say; a second one of the same name is refused
  if (ne == NIM_DELETE) return std::exchange(var, false);
  if (denemeHaberYok || (ne == NIM_ADD && var)) return false;
  if (ne == NIM_ADD) var = true;
  return true;
}
static std::wstring denemeYaz;
static std::vector<uint32_t> odaEkran, odaTemel; // ekran: blurred desktop + tint · temel: with the sharp web of the colour on top (without text)
struct OdaSatir {
  std::wstring ad, orta, sag;
  float oran;
  bool soluk;
  std::wstring konu, metin, adres;
  int tur = 0;
  bool uyari = false;
}; // kind 3: a record of two lines (account, transaction): konu = the state at the lower right, adres = what a click copies
static std::vector<OdaSatir> odaSatirlar; // tur: 0 one line (account, name) · 1 message · 2 mail; uyari: the signature does not match
struct OdaSatirYer {
  RECT r;
  int i;
};
static std::vector<OdaSatirYer> odaSatirYeri;
static void odaListeSil() { // the places on the screen point into the list: they go with it
  odaSatirlar.clear();
  odaSatirYeri.clear();
}
static RECT odaGeriYeri{0, 0, 0, 0}, odaCevapYeri{0, 0, 0, 0};
static std::string odaListeTur;
static int odaListeBas = 0, odaListeSon = 0, odaAcikSatir = -1, odaAcikMetinUst = 0;
static bool odaAcikTasiyor = false; // places of the drawn rows · first visible one in the list · open record (-1: the list)
static std::wstring
    odaDurumYazi; // the list on the left (accounts, names) · result below the button      // cizgi yalniz: the half-transparent background of the colour is not drawn · denemeKay: in the check build the windows stand outside the screen
static bool odaSonuyor = false;
static double odaSonBas = 0, odaCikisBas = 0;
static bool odaAciliyor = false, odaKapaniyor = false, odaHazir = false, odaYaziBitti = false;
static double odaBas = 0, odaVaris = 0;
static HFONT odaYazi = nullptr, odaCiktiYazi = nullptr;
static HBRUSH odaAlanFirca = nullptr, odaCiktiFirca = nullptr;
static HWND ozDugme[5] = {nullptr, nullptr, nullptr, nullptr, nullptr}, ozCik = nullptr, ozAyar[3] = {nullptr, nullptr, nullptr};
static std::vector<OdaKutu> odaKutular;
static std::vector<OdaEtiket> odaEtiketler;
static std::vector<OdaIsik> odaIsiklar;
static float yumusak(float x) {
  x = std::clamp(x, 0.f, 1.f);
  return x * x * (3 - 2 * x);
}
static std::wstring buyukHarf(const std::wstring& k) {
  std::wstring o(k.size() * 2 + 2, 0);
  int n = LCMapStringEx(ingilizce ? L"en-US" : L"tr-TR", LCMAP_UPPERCASE | LCMAP_LINGUISTIC_CASING, k.c_str(), (int)k.size(), &o[0], (int)o.size(),
                        nullptr, nullptr, 0);
  o.resize((size_t)std::max(0, n));
  return o;
}
static Gdiplus::Color odaRenk(int renk, float a) {
  return Gdiplus::Color((BYTE)std::clamp(a * 255, 0.f, 255.f), (BYTE)R4[renk][0], (BYTE)R4[renk][1], (BYTE)R4[renk][2]);
}
static void yuvarlak(Gdiplus::GraphicsPath& y, const Gdiplus::RectF& r, float c) {
  float e = c * 2;
  y.AddArc(r.X, r.Y, e, e, 180, 90);
  y.AddArc(r.GetRight() - e, r.Y, e, e, 270, 90);
  y.AddArc(r.GetRight() - e, r.GetBottom() - e, e, e, 0, 90);
  y.AddArc(r.X, r.GetBottom() - e, e, e, 90, 90);
  y.CloseFigure();
}
static HBITMAP odaYuzey(HDC& dc, int w, int h, uint32_t** px) {
  BITMAPINFO bi{};
  bi.bmiHeader.biSize = sizeof bi.bmiHeader;
  bi.bmiHeader.biWidth = w;
  bi.bmiHeader.biHeight = -h;
  bi.bmiHeader.biPlanes = 1;
  bi.bmiHeader.biBitCount = 32;
  void* v = nullptr;
  dc = CreateCompatibleDC(nullptr);
  HBITMAP b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &v, nullptr, 0);
  SelectObject(dc, b);
  if (px) *px = (uint32_t*)v;
  return b;
}

// preparation (its own thread): splits the picture into "the chosen colour" and "the others"; draws the area of the chosen colour sharp at the inner scale and makes its half sizes
static void odaHazirla(int renk, std::vector<uint32_t> resim, int rw, int rh, float sc, int nesil) {
  double t0 = simdiMs();
  std::vector<uint32_t> diger((size_t)rw * rh), secili((size_t)rw * rh);
  for (size_t i = 0; i < resim.size(); i++) {
    uint32_t p = resim[i];
    int a = p >> 24;
    if (!a) continue;
    float r = ((p >> 16) & 255) * 255.f / a, g = ((p >> 8) & 255) * 255.f / a, b = (p & 255) * 255.f / a;
    int en = 0;
    float enUz = 1e9f;
    for (int k = 0; k < 4; k++) {
      float u = (r - R4[k][0]) * (r - R4[k][0]) + (g - R4[k][1]) * (g - R4[k][1]) + (b - R4[k][2]) * (b - R4[k][2]);
      if (u < enUz) {
        enUz = u;
        en = k;
      }
    }
    (en == renk ? secili : diger)[i] = p;
  }
  std::vector<uint32_t>().swap(resim);
  float x0 = 1e9f, y0 = 1e9f, x1 = -1e9f, y1 = -1e9f;
  for (auto& dl : dallar)
    if (dl.renk == renk)
      for (size_t i = 0; i + 1 < dl.p.size(); i += 2) {
        x0 = std::min(x0, dl.p[i]);
        x1 = std::max(x1, dl.p[i]);
        y0 = std::min(y0, dl.p[i + 1]);
        y1 = std::max(y1, dl.p[i + 1]);
      }
  for (int i : renkUclari[renk]) {
    x0 = std::min(x0, uclar[i].x);
    x1 = std::max(x1, uclar[i].x);
    y0 = std::min(y0, uclar[i].y);
    y1 = std::max(y1, uclar[i].y);
  }
  x0 -= 20;
  y0 -= 20;
  x1 += 20;
  y1 += 20;
  int W = (int)ceilf((x1 - x0) * sc), H = (int)ceilf((y1 - y0) * sc), cizilen = 0;
  std::vector<OdaKat> katlar(1);
  katlar[0].w = W;
  katlar[0].h = H;
  katlar[0].p.assign((size_t)W * H, 0);
  {
    Gdiplus::Bitmap b(W, H, W * 4, PixelFormat32bppPARGB, (BYTE*)katlar[0].p.data());
    Gdiplus::Graphics g(&b);
    auto X1 = [&](float x) { return (x - x0) * sc; };
    auto Y1 = [&](float y) { return (y - y0) * sc; };
    {
      g.SetSmoothingMode(Gdiplus::SmoothingModeNone);
      Gdiplus::Pen k(odaRenk(renk, 0.2f), 1.f); // web: many thin lines; without smoothing (fast and sharp)
      for (int i : renkBaglari[renk]) {
        const Bag& bg = baglar[i];
        const Uc &u = uclar[bg.a], &v = uclar[bg.b];
        k.SetColor(odaRenk(renk, bg.alfa));
        g.DrawLine(&k, X1(u.x), Y1(u.y), X1(v.x), Y1(v.y));
        cizilen++;
      }
    }
    g.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
    for (auto& dl : dallar)
      if (dl.renk == renk) {
        size_t n = dl.p.size() / 2;
        std::vector<Gdiplus::PointF> p(n);
        for (size_t i = 0; i < n; i++) p[i] = Gdiplus::PointF(X1(dl.p[2 * i]), Y1(dl.p[2 * i + 1]));
        float a = std::min(1.f, 190 * (0.25f + 0.75f * std::max(0.f, 1 - (float)hypot(dl.p[0] - GX, (dl.p[1] - GY) * 1.1) / (float)(GW * 0.62))) *
                                    (dl.derinlik / 7.f) / 255);
        Gdiplus::Pen k(odaRenk(renk, a), std::max(1.f, dl.kalin * 0.6f * sc));
        k.SetLineJoin(Gdiplus::LineJoinRound);
        k.SetStartCap(Gdiplus::LineCapRound);
        k.SetEndCap(Gdiplus::LineCapRound);
        g.DrawLines(&k, p.data(), (INT)n);
        if (dl.derinlik >= 4) {
          float r = (1.0f + dl.derinlik * 0.45f) * sc;
          Gdiplus::SolidBrush f(odaRenk(renk, 0.8f));
          g.FillEllipse(&f, p[n - 1].X - r, p[n - 1].Y - r, 2 * r, 2 * r);
        }
      }
    {
      Gdiplus::SolidBrush f(odaRenk(renk, 0.67f)), hale(odaRenk(renk, 0.06f));
      for (int i : renkUclari[renk]) {
        const Uc& u = uclar[i];
        float x = X1(u.x), y = Y1(u.y), r = u.r * sc;
        g.FillEllipse(&hale, x - 3 * r, y - 3 * r, 6 * r, 6 * r);
        g.FillEllipse(&f, x - r, y - r, 2 * r, 2 * r);
      }
    }
  }
  while (katlar.size() < 4 && katlar.back().w > 96) { // half sizes: so that it does not flicker when small
    const OdaKat& u = katlar.back();
    OdaKat y;
    y.w = u.w / 2;
    y.h = u.h / 2;
    y.p.resize((size_t)y.w * y.h);
    for (int j = 0; j < y.h; j++)
      for (int i = 0; i < y.w; i++) {
        const uint32_t *a = &u.p[(size_t)(2 * j) * u.w + 2 * i], *b = a + u.w;
        uint32_t o = 0;
        for (int c = 0; c < 32; c += 8) o |= ((((a[0] >> c) & 255) + ((a[1] >> c) & 255) + ((b[0] >> c) & 255) + ((b[1] >> c) & 255) + 2) >> 2) << c;
        y.p[(size_t)j * y.w + i] = o;
      }
    katlar.push_back(std::move(y));
  }
  gunluk("oda hazirligi: renk %d, %dx%d, %d orgu cizgisi, %d kat, %.0f ms", renk, W, H, cizilen, (int)katlar.size(), simdiMs() - t0);
  std::lock_guard<std::mutex> k(odaKilit);
  if (nesil != odaNesil) return;
  odaKatlar.swap(katlar);
  odaDiger.swap(diger);
  odaSecili.swap(secili);
  odaQx = (float)(x0 - GX);
  odaQy = (float)(y0 - GY);
  odaKatVar = true;
}
// puts an image (colour multiplied by alpha) scaled on the stage: target = (kx, ky) + source * k
static void odaYapistir(const uint32_t* src, int sw, int sh, float kx, float ky, float k, float alfa) {
  if (alfa <= 0.003f || k <= 0 || !sahnePx) return;
  const int a256 = (int)(std::min(1.f, alfa) * 256 + 0.5f);
  int x0 = std::max(0, (int)floorf(kx)), x1 = std::min(sahneW, (int)ceilf(kx + sw * k)), y0 = std::max(0, (int)floorf(ky)),
      y1 = std::min(sahneH, (int)ceilf(ky + sh * k));
  if (x0 >= x1 || y0 >= y1) return;
  std::vector<int> xi((size_t)(x1 - x0)), xf((size_t)(x1 - x0));
  for (int x = x0; x < x1; x++) {
    float sx = (x + 0.5f - kx) / k - 0.5f;
    int i = (int)floorf(sx);
    xi[(size_t)(x - x0)] = i;
    xf[(size_t)(x - x0)] = (int)((sx - i) * 256);
  }
  for (int y = y0; y < y1; y++) {
    float sy = (y + 0.5f - ky) / k - 0.5f;
    int j = (int)floorf(sy), fy = (int)((sy - j) * 256);
    if (j < -1 || j >= sh) continue;
    const uint32_t *r0 = src + (size_t)std::max(j, 0) * sw, *r1 = src + (size_t)std::min(j + 1, sh - 1) * sw;
    uint32_t* hd = sahnePx + (size_t)y * sahneW + x0;
    for (int x = 0; x < x1 - x0; x++) {
      int i = xi[(size_t)x];
      if (i < -1 || i >= sw) continue;
      int i0 = std::max(i, 0), i1 = std::min(i + 1, sw - 1), fx = xf[(size_t)x];
      uint32_t p00 = r0[i0], p01 = r0[i1], p10 = r1[i0], p11 = r1[i1];
      if (!(p00 | p01 | p10 | p11)) continue;
      int w00 = (256 - fx) * (256 - fy), w01 = fx * (256 - fy), w10 = (256 - fx) * fy, w11 = fx * fy;
      uint32_t eski = hd[x], yeni = 0;
      int A = ((int)(((p00 >> 24) * w00 + (p01 >> 24) * w01 + (p10 >> 24) * w10 + (p11 >> 24) * w11) >> 16) * a256) >> 8;
      if (!A) continue;
      for (int c = 0; c < 32; c += 8) {
        int v =
            c == 24
                ? A
                : ((int)((((p00 >> c) & 255) * w00 + ((p01 >> c) & 255) * w01 + ((p10 >> c) & 255) * w10 + ((p11 >> c) & 255) * w11) >> 16) * a256) >>
                      8;
        yeni |= (uint32_t)std::min(255, v + (int)((eski >> c) & 255) * (255 - A) / 255) << c;
      }
      hd[x] = yeni;
    }
  }
}
static void sahneSun() {
  POINT sifir{0, 0}, yer{sahneX + denemeKay, sahneY};
  SIZE b{sahneW, sahneH};
  BLENDFUNCTION bf{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
  UpdateLayeredWindow(sahne, nullptr, &yer, &b, sahneDC, &sifir, 0, &bf, ULW_ALPHA);
}
// one frame of the passage (t: 0 outside .. 1 inside)
static void sahneKare(float t) {
  if (!sahnePx) return;
  GdiFlush();
  memset(sahnePx, 0, (size_t)sahneW * sahneH * 4);
  float e = yumusak(t), sc = oS0 * powf(oS1 / oS0, e), jx = oFx + (oJ0x - oFx) * sc / oS0, jy = oFy + (oJ0y - oFy) * sc / oS0, buyume = sc / oS0;
  {
    std::lock_guard<std::mutex> kl(odaKilit);
    if (!odaKatVar) {
      if (!sabit.empty() && PW == odaRW && PH == odaRH) odaYapistir(sabit.data(), PW, PH, jx - oRx * buyume, jy - oRy * buyume, buyume, 1);
    } else {
      float keskin = yumusak((e - 0.08f) / 0.3f); // from the layer at the scale of the picture to the sharp drawing
      odaYapistir(odaDiger.data(), odaRW, odaRH, jx - oRx * buyume, jy - oRy * buyume, buyume, 1 - yumusak(t / 0.5f)); // the other colours fade out
      odaYapistir(odaSecili.data(), odaRW, odaRH, jx - oRx * buyume, jy - oRy * buyume, buyume, 1 - keskin);
      if (keskin > 0 && !odaKatlar.empty()) {
        float k = sc / oS1;
        size_t m = 0;
        while (m + 1 < odaKatlar.size() && k < 0.62f) {
          k *= 2;
          m++;
        }
        odaYapistir(odaKatlar[m].p.data(), odaKatlar[m].w, odaKatlar[m].h, jx + odaQx * sc, jy + odaQy * sc, k, keskin);
      }
    }
  }
  float g = yumusak((t - 0.3f) / 0.7f); // going in, the lines fade softly around the room (no edge, no frame)
  if (g > 0.003f && !odaMaske.empty()) {
    int gi = (int)(g * 256);
    size_t n = (size_t)sahneW * sahneH;
    for (size_t i = 0; i < n; i++) {
      uint32_t p = sahnePx[i];
      if (!p) continue;
      int m = 255 - (((255 - odaMaske[i]) * gi) >> 8);
      if (m >= 255) continue;
      sahnePx[i] =
          ((((p >> 24) * m) / 255) << 24) | (((((p >> 16) & 255) * m) / 255) << 16) | (((((p >> 8) & 255) * m) / 255) << 8) | (((p & 255) * m) / 255);
    }
  }
  if (g > 0.003f && !odaMaske.empty() &&
      !sahneCizgiYalniz) { // background: a half-transparent tint of the entered colour (going into orange: orange glass); soft edge, no frame
    const float* c = R4[ozRenk];
    int tr = (int)(c[0] * 0.45f + 26 * 0.38f), tg = (int)(c[1] * 0.45f + 13 * 0.38f), tb = (int)(c[2] * 0.45f + 46 * 0.38f),
        kuvvet = (int)(g * 0.80f * 256);
    size_t n = (size_t)sahneW * sahneH;
    for (size_t i = 0; i < n; i++) {
      int m = odaMaske[i];
      if (!m) continue;
      int a = (m * kuvvet) >> 8;
      uint32_t p = sahnePx[i];
      int kalan = 255 - (int)(p >> 24);
      sahnePx[i] = ((uint32_t)std::min(255, (int)(p >> 24) + a * kalan / 255) << 24) |
                   ((uint32_t)std::min(255, (int)((p >> 16) & 255) + tr * a / 255 * kalan / 255) << 16) |
                   ((uint32_t)std::min(255, (int)((p >> 8) & 255) + tg * a / 255 * kalan / 255) << 8) |
                   (uint32_t)std::min(255, (int)(p & 255) + tb * a / 255 * kalan / 255);
    }
  }
  if (!sahneCizgiYalniz &&
      odaEkran.size() ==
          (size_t)sahneW *
              sahneH) { // ground: blurred desktop + tint of the colour; appears while going in and covers the screen on arrival (the same image as the ground of the room)
    int gi = (int)(yumusak((t - 0.04f) / 0.62f) * 256);
    size_t n = (size_t)sahneW * sahneH;
    const uint32_t* z = odaEkran.data();
    if (gi > 0)
      for (size_t i = 0; i < n; i++) {
        uint32_t p = sahnePx[i], q = z[i];
        int f = ((255 - (int)(p >> 24)) * gi) >> 8;
        if (!f) continue;
        sahnePx[i] = ((uint32_t)std::min(255, (int)(p >> 24) + f) << 24) |
                     ((uint32_t)std::min(255, (int)((p >> 16) & 255) + (((int)((q >> 16) & 255) * f) >> 8)) << 16) |
                     ((uint32_t)std::min(255, (int)((p >> 8) & 255) + (((int)((q >> 8) & 255) * f) >> 8)) << 8) |
                     (uint32_t)std::min(255, (int)(p & 255) + (((int)(q & 255) * f) >> 8));
      }
  }
}
// title: name of the colour and of the work, on top of the lines; only a soft shadow behind it (no box). Drawn once into a layer of its own.
static std::vector<uint32_t> odaYaziKat;
static int odaYaziW = 0, odaYaziH = 0;
static void odaYaziHazirla() {
  odaYaziW = olc(380);
  odaYaziH = olc(104);
  odaYaziKat.assign((size_t)odaYaziW * odaYaziH, 0);
  Gdiplus::Bitmap b(odaYaziW, odaYaziH, odaYaziW * 4, PixelFormat32bppPARGB, (BYTE*)odaYaziKat.data());
  Gdiplus::Graphics g(&b);
  g.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
  g.SetTextRenderingHint(Gdiplus::TextRenderingHintAntiAlias);
  const Ozellik& o = OZELLIK[ozRenk];
  std::wstring bs = o.baslik;
  size_t ay = bs.find(L" \u00B7 ");
  std::wstring renkAdi = buyukHarf(ay == std::wstring::npos ? bs : bs.substr(0, ay)), isAdi = ay == std::wstring::npos ? bs : bs.substr(ay + 3);
  if (!isAdi.empty()) isAdi = buyukHarf(isAdi.substr(0, 1)) + isAdi.substr(1);
  Gdiplus::FontFamily aile(L"Segoe UI"), hafif(L"Segoe UI Light");
  Gdiplus::Font fKucuk(&aile, (float)olc(12), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  float boy = (float)olc(44);
  {
    Gdiplus::Font f0(&hafif, boy, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
    Gdiplus::RectF olcu;
    g.MeasureString(isAdi.c_str(), -1, &f0, Gdiplus::PointF(0, 0), &olcu);
    float sigan = (float)olc(322);
    if (olcu.Width > sigan) boy = std::max((float)olc(26), boy * sigan / olcu.Width);
  }
  Gdiplus::Font fBaslik(&hafif, boy, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  float x = (float)olc(12), y = (float)olc(10), ad = olc(10) / 10.f;
  {
    Gdiplus::SolidBrush golge(Gdiplus::Color(9, 12, 5, 26));
    for (int dy = -4; dy <= 4; dy++)
      for (int dx = -4; dx <= 4; dx++) {
        if (dx * dx + dy * dy > 18) continue;
        g.DrawString(isAdi.c_str(), -1, &fBaslik, Gdiplus::PointF(x - olc(4) + dx * ad, y + olc(16) + dy * ad), &golge);
        g.DrawString(renkAdi.c_str(), -1, &fKucuk, Gdiplus::PointF(x + olc(34) + dx * ad, y - olc(2) + dy * ad), &golge);
      }
  }
  Gdiplus::SolidBrush acik(Gdiplus::Color(255, 245, 239, 225)), renkli(odaRenk(ozRenk, 1));
  g.FillRectangle(&renkli, x, y + olc(6), (float)olc(26), (float)olc(3));
  g.DrawString(renkAdi.c_str(), -1, &fKucuk, Gdiplus::PointF(x + olc(34), y - olc(2)), &acik);
  g.DrawString(isAdi.c_str(), -1, &fBaslik, Gdiplus::PointF(x - olc(4), y + olc(16)), &acik);
}
static void sahneYaziCiz(float alfa) {
  if (!odaYaziKat.empty()) odaYapistir(odaYaziKat.data(), odaYaziW, odaYaziH, (float)(odaX + olc(28)), (float)(odaY + olc(30)), 1, alfa);
}
static void odaKivilcim(int renk, int adet) {
  if (!sahne || !odaHazir || renk != ozRenk || renkUclari[renk].empty()) return;
  for (int i = 0; i < adet && odaIsiklar.size() < 48; i++)
    odaIsiklar.push_back(
        {renkUclari[renk][(size_t)(olay.sayi() * renkUclari[renk].size()) % renkUclari[renk].size()], -rast(0, 0.25f), rast(0.22f, 0.34f)});
}
static void sahneIsiklar(float dt) { // lights that run over the still image
  GdiFlush();
  memcpy(sahnePx, odaDuran.data(), odaDuran.size() * 4);
  if (odaIsiklar.empty()) return;
  Gdiplus::Bitmap b(sahneW, sahneH, sahneW * 4, PixelFormat32bppPARGB, (BYTE*)sahnePx);
  Gdiplus::Graphics g(&b);
  g.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
  const float* c = R4[ozRenk];
  BYTE r = (BYTE)(c[0] + (255 - c[0]) * 0.5f), gr = (BYTE)(c[1] + (255 - c[1]) * 0.5f), bl = (BYTE)(c[2] + (255 - c[2]) * 0.5f);
  for (size_t i = odaIsiklar.size(); i--;) {
    OdaIsik& s = odaIsiklar[i];
    s.t += dt * s.hiz;
    if (s.t >= 1) {
      odaIsiklar.erase(odaIsiklar.begin() + i);
      continue;
    }
    if (s.t < 0) continue;
    float x, y;
    yolda(yollar[s.uc], s.t, x, y);
    float px = oJ1x + (float)(x - GX) * oS1, py = oJ1y + (float)(y - GY) * oS1, yc = (float)olc(3);
    int ix = std::clamp((int)px, 0, sahneW - 1), iy = std::clamp((int)py, 0, sahneH - 1);
    float m = odaMaske.empty() ? 1.f : odaMaske[(size_t)iy * sahneW + ix] / 255.f;
    if (m < 0.05f) continue;
    for (int h = 3; h >= 1; h--) {
      Gdiplus::SolidBrush f(Gdiplus::Color((BYTE)((h == 1 ? 235 : 30) * m), r, gr, bl));
      float rr = yc * (h == 1 ? 1.f : h * 1.9f);
      g.FillEllipse(&f, px - rr, py - rr, 2 * rr, 2 * rr);
    }
  }
}
