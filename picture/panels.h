// ---------------------------------------------------------------- look of the panels: wallet and confirm windows in the same style as the rooms
// Dark glass without a frame: behind it the blurred desktop + tint of the colour. Texts are drawn into the window's image, text fields stand transparent on it
// (pattern brush), buttons are drawn by hand. Can be moved by any empty place. Measure: 1 unit = 1 pixel at 1920x1080 (as in the rooms).
struct Panel;
typedef void (*PanelCizim)(Panel&, Gdiplus::Graphics&);
struct Panel {
  HWND p = nullptr;
  int g = 0, y = 0, renk = 0;
  float s = 1;
  HDC dc = nullptr;
  HBITMAP bmp = nullptr;
  uint32_t* px = nullptr;
  std::vector<uint32_t> zemin;
  HBRUSH desen = nullptr, kutuDesen = nullptr; // the ground of the window, and the same inside the box of a field
  HFONT yazi = nullptr, metin = nullptr;
  PanelCizim ciz = nullptr;
  HWND odak = nullptr; // odakGeri
  std::wstring durum;
};
static int pw(const Panel& P, float v) { return (int)lroundf(v * P.s); }
static int pyazi(const Panel& P, float v) {
  return std::max(pw(P, v), MulDiv(12, (int)GetDpiForSystem(), 96));
} // size of text: like oyazi, never below 12 points
// ground: the screen below the window is made smaller, three box blurs, made larger again while mixed with the tint; fine grain on top, a thin line at the edge
static void panelZemin(Panel& P, int ex, int ey) {
  const int W = P.g, H = P.y, K = 8, kw = (W + K - 1) / K, kh = (H + K - 1) / K;
  std::vector<float> a((size_t)kw * kh * 3, 0), b(a.size());
  {
    HDC ek = GetDC(nullptr), dc;
    uint32_t* px = nullptr;
    HBITMAP bm = odaYuzey(dc, W, H, &px);
    if (denemeKay) ornekMasaustu(px, W, H);
    else BitBlt(dc, 0, 0, W, H, ek, ex, ey, SRCCOPY);
    GdiFlush();
    ReleaseDC(nullptr, ek);
    for (int y = 0; y < kh; y++)
      for (int x = 0; x < kw; x++) {
        int r = 0, g = 0, bl = 0, n = 0;
        for (int j = y * K; j < std::min(H, y * K + K); j += 2)
          for (int i = x * K; i < std::min(W, x * K + K); i += 2) {
            uint32_t p = px[(size_t)j * W + i];
            r += (p >> 16) & 255;
            g += (p >> 8) & 255;
            bl += p & 255;
            n++;
          }
        float* h = &a[((size_t)y * kw + x) * 3];
        if (n) {
          h[0] = (float)r / n;
          h[1] = (float)g / n;
          h[2] = (float)bl / n;
        }
      }
    DeleteDC(dc);
    DeleteObject(bm);
  }
  const int R = std::max(2, (int)lroundf(5 * P.s));
  for (int gecis = 0; gecis < 3; gecis++) {
    for (int y = 0; y < kh; y++)
      for (int c = 0; c < 3; c++) {
        float t = 0;
        for (int x = -R; x <= R; x++) t += a[((size_t)y * kw + std::clamp(x, 0, kw - 1)) * 3 + c];
        for (int x = 0; x < kw; x++) {
          b[((size_t)y * kw + x) * 3 + c] = t / (2 * R + 1);
          t += a[((size_t)y * kw + std::min(kw - 1, x + R + 1)) * 3 + c] - a[((size_t)y * kw + std::max(0, x - R)) * 3 + c];
        }
      }
    for (int x = 0; x < kw; x++)
      for (int c = 0; c < 3; c++) {
        float t = 0;
        for (int y = -R; y <= R; y++) t += b[((size_t)std::clamp(y, 0, kh - 1) * kw + x) * 3 + c];
        for (int y = 0; y < kh; y++) {
          a[((size_t)y * kw + x) * 3 + c] = t / (2 * R + 1);
          t += b[((size_t)std::min(kh - 1, y + R + 1) * kw + x) * 3 + c] - b[((size_t)std::max(0, y - R) * kw + x) * 3 + c];
        }
      }
  }
  // tint: the bright form of the colour at the upper right, the dark one in the middle, near-black purple at the lower left (as in the rooms). A little more covered because the window is small: text must be readable on any ground
  const float* c = R4[P.renk];
  float doy = P.renk == 0 ? 0.72f : 1.f, gri = 0.299f * c[0] + 0.587f * c[1] + 0.114f * c[2], zemin[3] = {14, 7, 30}, parlak[3], orta[3], koyu[3];
  for (int k = 0; k < 3; k++) {
    float t = gri + (c[k] - gri) * doy;
    parlak[k] = t * 0.80f + 10;
    orta[k] = t * 0.40f + zemin[k] * 0.9f;
    koyu[k] = t * 0.07f + zemin[k] * 0.95f;
  }
  P.zemin.resize((size_t)W * H);
  float mx = W * 0.92f, my = H * 0.04f, enUz = hypotf((float)W, (float)H) * 0.95f;
  uint32_t tohum = 2463534242u;
  for (int y = 0; y < H; y++) {
    float sy = (y + 0.5f) / K - 0.5f;
    int j = std::clamp((int)floorf(sy), 0, kh - 1), j1 = std::min(kh - 1, j + 1);
    float fy = std::clamp(sy - j, 0.f, 1.f);
    for (int x = 0; x < W; x++) {
      float sx = (x + 0.5f) / K - 0.5f;
      int i = std::clamp((int)floorf(sx), 0, kw - 1), i1 = std::min(kw - 1, i + 1);
      float fx = std::clamp(sx - i, 0.f, 1.f);
      float u = hypotf(x - mx, (y - my) * 1.15f) / enUz, g1 = yumusak(u / 0.50f), g2 = yumusak((u - 0.40f) / 0.60f),
            alfa = 0.70f + 0.13f * g1 + 0.12f * g2;
      tohum ^= tohum << 13;
      tohum ^= tohum >> 17;
      tohum ^= tohum << 5;
      float kum = ((tohum & 255) / 255.f - 0.5f) * 5.f;
      uint32_t o = 0xFF000000;
      const float *p00 = &a[((size_t)j * kw + i) * 3], *p01 = &a[((size_t)j * kw + i1) * 3], *p10 = &a[((size_t)j1 * kw + i) * 3],
                  *p11 = &a[((size_t)j1 * kw + i1) * 3];
      bool kenar = x == 0 || y == 0 || x == W - 1 || y == H - 1;
      for (int k = 0; k < 3; k++) {
        float v = (p00[k] * (1 - fx) + p01[k] * fx) * (1 - fy) + (p10[k] * (1 - fx) + p11[k] * fx) * fy, t = parlak[k] + (orta[k] - parlak[k]) * g1;
        t += (koyu[k] - t) * g2;
        float son = v * 0.40f * (1 - alfa) + t * alfa + kum;
        if (kenar) son += (255 - son) * 0.20f;
        o |= (uint32_t)std::clamp((int)son, 0, 255) << (16 - 8 * k);
      }
      P.zemin[(size_t)y * W + x] = o;
    }
  }
}
static void panelCiz(Panel& P) { // ground + texts of the window; nothing is drawn below fields and buttons
  if (!P.px || P.zemin.size() != (size_t)P.g * P.y) return;
  GdiFlush();
  memcpy(P.px, P.zemin.data(), P.zemin.size() * 4);
  {
    Gdiplus::Bitmap b(P.g, P.y, P.g * 4, PixelFormat32bppRGB, (BYTE*)P.px);
    Gdiplus::Graphics g(&b);
    g.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
    g.SetTextRenderingHint(Gdiplus::TextRenderingHintAntiAliasGridFit);
    if (P.ciz) P.ciz(P, g);
  }
  if (P.p) {
    InvalidateRect(P.p, nullptr, FALSE);
    UpdateWindow(P.p);
  }
}
static void panelKapat(Panel& P) {
  if (P.px) {
    GdiFlush();
    SecureZeroMemory(P.px, (size_t)P.g * P.y * 4);
  } // the window's image can still hold 24 words or a message
  if (P.desen) DeleteObject(P.desen);
  if (P.kutuDesen) DeleteObject(P.kutuDesen);
  if (P.dc) DeleteDC(P.dc);
  if (P.bmp) DeleteObject(P.bmp);
  if (P.yazi) DeleteObject(P.yazi);
  if (P.metin) DeleteObject(P.metin);
  P = Panel{};
}
static HWND tepsiUzerinde = nullptr; // the row under the mouse in the window of the icon
static void panelDugmeCiz(
    Panel& P,
    const DRAWITEMSTRUCT* di) { // GWLP_USERDATA: 0 text button (thin frame) · 1 main button (filled with the colour) · 2 box, empty · 3 box, checked
  HWND d = di->hwndItem;
  int g = di->rcItem.right, y = di->rcItem.bottom;
  POINT p{0, 0};
  MapWindowPoints(d, P.p, &p, 1);
  if (!P.dc || g < 4 || y < 4) return;
  HDC dc;
  HBITMAP bm = odaYuzey(dc, g, y, nullptr);
  BitBlt(dc, 0, 0, g, y, P.dc, p.x, p.y, SRCCOPY);
  {
    Gdiplus::Graphics gr(dc);
    gr.SetSmoothingMode(Gdiplus::SmoothingModeAntiAlias);
    gr.SetTextRenderingHint(Gdiplus::TextRenderingHintAntiAliasGridFit);
    wchar_t yazi[80] = L"";
    GetWindowTextW(d, yazi, 80);
    int tur = (int)GetWindowLongPtrW(d, GWLP_USERDATA);
    bool basili = (di->itemState & ODS_SELECTED) != 0, odak = (di->itemState & ODS_FOCUS) != 0, kapali = (di->itemState & ODS_DISABLED) != 0;
    const float* c = R4[P.renk];
    Gdiplus::FontFamily aile(L"Segoe UI");
    Gdiplus::StringFormat orta;
    orta.SetAlignment(Gdiplus::StringAlignmentCenter);
    orta.SetLineAlignment(Gdiplus::StringAlignmentCenter);
    if (tur == 1) {
      Gdiplus::GraphicsPath yol;
      yuvarlak(yol, Gdiplus::RectF(1, 1, g - 2.f, y - 2.f), (float)pw(P, 15));
      Gdiplus::LinearGradientBrush dolgu(
          Gdiplus::PointF(0, 0), Gdiplus::PointF((float)g, (float)y),
          Gdiplus::Color(255, (BYTE)(c[0] + (255 - c[0]) * 0.30f), (BYTE)(c[1] + (255 - c[1]) * 0.30f), (BYTE)(c[2] + (255 - c[2]) * 0.30f)),
          Gdiplus::Color(255, (BYTE)(c[0] * 0.86f), (BYTE)(c[1] * 0.86f), (BYTE)(c[2] * 0.86f)));
      gr.FillPath(&dolgu, &yol);
      Gdiplus::Pen isik(Gdiplus::Color(80, 255, 255, 255), 1.f);
      gr.DrawLine(&isik, (float)pw(P, 15), 1.5f, (float)(g - pw(P, 15)), 1.5f);
      if (basili) {
        Gdiplus::SolidBrush b(Gdiplus::Color(64, 10, 4, 24));
        gr.FillPath(&b, &yol);
      }
      if (kapali) {
        Gdiplus::SolidBrush b(Gdiplus::Color(150, 16, 9, 34));
        gr.FillPath(&b, &yol);
      } else if (odak) {
        Gdiplus::Pen k(Gdiplus::Color(210, 255, 255, 255), 1.6f);
        gr.DrawPath(&k, &yol);
      }
      float parlak = isiklilik(c[0] + (255 - c[0]) * 0.1f, c[1] + (255 - c[1]) * 0.1f, c[2] + (255 - c[2]) * 0.1f);
      Gdiplus::SolidBrush yb(kapali           ? Gdiplus::Color(190, 255, 255, 255)
                             : parlak > 0.19f ? Gdiplus::Color(255, 26, 13, 46)
                                              : Gdiplus::Color(255, 255, 255, 255));
      Gdiplus::Font f(&aile, (float)pw(P, 18), Gdiplus::FontStyleBold, Gdiplus::UnitPixel);
      gr.DrawString(yazi, -1, &f, Gdiplus::RectF(0, 0, (float)g, (float)y), &orta, &yb);
    } else if (tur >=
               4) { // row: text on the left, small text or a switch on the right (5 off, 6 on); 10 + colour: with a dot of that colour in front
      const bool uzerinde = tepsiUzerinde == d;
      if (odak || basili || uzerinde) {
        Gdiplus::GraphicsPath yol;
        yuvarlak(yol, Gdiplus::RectF(0.5f, 0.5f, g - 1.f, y - 1.f), (float)pw(P, 10));
        Gdiplus::SolidBrush b(Gdiplus::Color(basili ? 46 : 26, 255, 255, 255));
        gr.FillPath(&b, &yol);
        if (odak) {
          Gdiplus::Pen k(Gdiplus::Color(150, 255, 255, 255), 1.f);
          gr.DrawPath(&k, &yol);
        }
      }
      float x = (float)pw(P, 16);
      if (tur >= 10) {
        const float* r = R4[tur - 10];
        const float n = (float)pw(P, 10);
        Gdiplus::SolidBrush b(
            Gdiplus::Color(255, (BYTE)(r[0] + (255 - r[0]) * 0.25f), (BYTE)(r[1] + (255 - r[1]) * 0.25f), (BYTE)(r[2] + (255 - r[2]) * 0.25f)));
        gr.FillEllipse(&b, x, (y - n) / 2, n, n);
        x += pw(P, 24);
      }
      Gdiplus::StringFormat sola, saga;
      sola.SetLineAlignment(Gdiplus::StringAlignmentCenter);
      sola.SetFormatFlags(Gdiplus::StringFormatFlagsNoWrap);
      sola.SetTrimming(Gdiplus::StringTrimmingEllipsisCharacter);
      saga.SetLineAlignment(Gdiplus::StringAlignmentCenter);
      saga.SetAlignment(Gdiplus::StringAlignmentFar);
      std::wstring sol = yazi, sag;
      if (const size_t s = sol.find(L'\t'); s != std::wstring::npos) {
        sag = sol.substr(s + 1);
        sol.resize(s);
      }
      Gdiplus::Font f(&aile, (float)pyazi(P, 16), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
          k(&aile, (float)pyazi(P, 14), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
      Gdiplus::SolidBrush sb(Gdiplus::Color(kapali ? 110 : 240, 255, 255, 255)), kb(Gdiplus::Color(200, 255, 255, 255));
      gr.DrawString(sol.c_str(), -1, &f, Gdiplus::RectF(x, 0, g - x - pw(P, 60), (float)y), &sola, &sb);
      if (!sag.empty()) gr.DrawString(sag.c_str(), -1, &k, Gdiplus::RectF(0, 0, (float)(g - pw(P, 14)), (float)y), &saga, &kb);
      if (tur == 5 || tur == 6) {
        const float w = (float)pw(P, 36), h = (float)pw(P, 20), sx = g - w - pw(P, 16), sy = (y - h) / 2, n = h - pw(P, 6);
        Gdiplus::GraphicsPath yol;
        yuvarlak(yol, Gdiplus::RectF(sx, sy, w, h), h / 2);
        const Gdiplus::Color ac(255, (BYTE)(c[0] + (255 - c[0]) * 0.45f), (BYTE)(c[1] + (255 - c[1]) * 0.45f), (BYTE)(c[2] + (255 - c[2]) * 0.45f));
        if (tur == 6) {
          Gdiplus::SolidBrush b(ac);
          gr.FillPath(&b, &yol);
        } else {
          Gdiplus::Pen b(Gdiplus::Color(170, 255, 255, 255), 1.2f);
          gr.DrawPath(&b, &yol);
        }
        Gdiplus::SolidBrush t(tur == 6 ? Gdiplus::Color(255, 26, 13, 46) : Gdiplus::Color(220, 255, 255, 255));
        gr.FillEllipse(&t, tur == 6 ? sx + w - n - pw(P, 3) : sx + pw(P, 3), sy + (h - n) / 2, n, n);
      }
    } else if (tur >= 2) {
      float k = (float)pw(P, 18), ky = (y - k) / 2;
      Gdiplus::GraphicsPath yol;
      yuvarlak(yol, Gdiplus::RectF(1, ky, k, k), (float)pw(P, 4));
      if (tur == 3) {
        Gdiplus::SolidBrush f(
            Gdiplus::Color(255, (BYTE)(c[0] + (255 - c[0]) * 0.45f), (BYTE)(c[1] + (255 - c[1]) * 0.45f), (BYTE)(c[2] + (255 - c[2]) * 0.45f)));
        gr.FillPath(&f, &yol);
        Gdiplus::Pen t(Gdiplus::Color(255, 26, 13, 46), 2.f);
        gr.DrawLine(&t, 1 + k * 0.24f, ky + k * 0.52f, 1 + k * 0.43f, ky + k * 0.71f);
        gr.DrawLine(&t, 1 + k * 0.43f, ky + k * 0.71f, 1 + k * 0.78f, ky + k * 0.30f);
      }
      Gdiplus::Pen cz(Gdiplus::Color(odak ? 235 : 150, 255, 255, 255), 1.2f);
      gr.DrawPath(&cz, &yol);
      Gdiplus::StringFormat sola;
      sola.SetLineAlignment(Gdiplus::StringAlignmentCenter);
      Gdiplus::Font f(&aile, (float)pyazi(P, 15), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
      Gdiplus::SolidBrush sb(Gdiplus::Color(odak || basili ? 255 : 196, 255, 255, 255));
      gr.DrawString(yazi, -1, &f, Gdiplus::RectF(k + pw(P, 12), 0, g - k - pw(P, 12), (float)y), &sola, &sb);
    } else {
      Gdiplus::GraphicsPath yol;
      yuvarlak(yol, Gdiplus::RectF(1, 1, g - 2.f, y - 2.f), (float)pw(P, 15));
      if (basili) {
        Gdiplus::SolidBrush b(Gdiplus::Color(28, 255, 255, 255));
        gr.FillPath(&b, &yol);
      }
      Gdiplus::Pen cz(Gdiplus::Color(odak ? 215 : 74, 255, 255, 255), 1.2f);
      gr.DrawPath(&cz, &yol);
      Gdiplus::Font f(&aile, (float)pyazi(P, 16), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
      Gdiplus::SolidBrush sb(Gdiplus::Color(odak || basili ? 255 : 205, 255, 255, 255));
      gr.DrawString(yazi, -1, &f, Gdiplus::RectF(0, 0, (float)g, (float)y), &orta, &sb);
    }
  }
  BitBlt(di->hDC, 0, 0, g, y, dc, 0, 0, SRCCOPY);
  DeleteDC(dc);
  DeleteObject(bm);
}
// messages common to the windows: show the image, fill behind the fields, draw the buttons, move by an empty place
static bool panelOrtak(Panel& P, HWND h, UINT m, WPARAM w, LPARAM l, LRESULT& s) {
  if (odakGeri(h, m, w, P.odak)) {
    s = 0;
    return true;
  }
  switch (m) {
  case WM_ERASEBKGND: s = 1; return true;
  case WM_PAINT: {
    PAINTSTRUCT p;
    HDC dc = BeginPaint(h, &p);
    if (P.dc) BitBlt(dc, 0, 0, P.g, P.y, P.dc, 0, 0, SRCCOPY);
    EndPaint(h, &p);
    s = 0;
    return true;
  }
  case WM_CTLCOLOREDIT:
  case WM_CTLCOLORSTATIC: {
    HDC dc = (HDC)w;
    POINT p{0, 0};
    MapWindowPoints((HWND)l, h, &p, 1);
    SetTextColor(dc, RGB(255, 255, 255));
    SetBkMode(dc, TRANSPARENT);
    if (!P.desen) {
      s = (LRESULT)GetStockObject(BLACK_BRUSH);
      return true;
    }
    SetBrushOrgEx(dc, -p.x, -p.y, nullptr);
    s = (LRESULT)(GetWindowLongW((HWND)l, GWL_STYLE) & ES_MULTILINE ? P.desen : P.kutuDesen);
    return true;
  }
  case WM_DRAWITEM:
    panelDugmeCiz(P, (const DRAWITEMSTRUCT*)l);
    s = TRUE;
    return true;
  case WM_NCHITTEST:
    s = DefWindowProcW(h, m, w, l);
    if (s == HTCLIENT) s = HTCAPTION;
    return true;
  }
  return false;
}
static WNDPROC panelAlanEski = nullptr;
static LRESULT CALLBACK panelAlanIslem(
    HWND h, UINT m, WPARAM w,
    LPARAM l) { // the wheel moves a box with many lines by three; at every change the field is drawn again (no traces on the transparent ground)
  if (m == WM_MOUSEWHEEL && (GetWindowLongW(h, GWL_STYLE) & ES_MULTILINE)) {
    SendMessageW(h, EM_LINESCROLL, 0, -3 * GET_WHEEL_DELTA_WPARAM(w) / 120);
    InvalidateRect(h, nullptr, TRUE);
    return 0;
  }
  LRESULT s = CallWindowProcW(panelAlanEski, h, m, w, l);
  if (m == WM_CHAR || m == WM_KEYDOWN || m == WM_VSCROLL || m == WM_LBUTTONDOWN || m == WM_LBUTTONUP || m == WM_SETTEXT || m == WM_PASTE ||
      m == WM_CUT || m == WM_KILLFOCUS || m == WM_SETFOCUS || m == EM_SETPASSWORDCHAR || (m == WM_MOUSEMOVE && (w & MK_LBUTTON)))
    InvalidateRect(h, nullptr, TRUE);
  return s;
}
static HWND panelAlan(Panel& P, const std::wstring& yazi, DWORD st, int kimlik, HFONT f, float x, float y, float g, float yk) {
  HWND c = CreateWindowExW(0, L"EDIT", yazi.c_str(), WS_CHILD | WS_VISIBLE | st, pw(P, x), pw(P, y), pw(P, g), pw(P, yk), P.p, (HMENU)(INT_PTR)kimlik,
                           ornek, nullptr);
  SendMessageW(c, WM_SETFONT, (WPARAM)f, TRUE);
  WNDPROC e = (WNDPROC)SetWindowLongPtrW(c, GWLP_WNDPROC, (LONG_PTR)(WNDPROC)korunan<panelAlanIslem>);
  if (!panelAlanEski) panelAlanEski = e;
  return c;
}
static HWND panelGirdi(Panel& P, DWORD st, int kimlik, float x0, float x1, float y) { // a field of one line in the box of panelGirdiKutu
  return panelAlan(P, L"", st | ES_AUTOHSCROLL, kimlik, P.yazi, x0 + 4, y + 5, x1 - x0 - 8, 32);
}
static HWND panelDugme(Panel& P, const wchar_t* yazi, int kimlik, int tur, float x, float y, float g, float yk) {
  HWND c = CreateWindowExW(0, L"BUTTON", yazi, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW, pw(P, x), pw(P, y), pw(P, g), pw(P, yk), P.p,
                           (HMENU)(INT_PTR)kimlik, ornek, nullptr);
  SetWindowLongPtrW(c, GWLP_USERDATA, tur);
  return c;
}
// makes the window: in the middle of the screen with the mouse, gen x yuk units. In the check build (denemeKay) it opens outside the screen and does not come to the front.
static float panelOlcek(const MONITORINFO& mi, float gen, float yuk) { // of a window of this size on this screen: grows with the scale of Windows, fits the screen
  const int mw = mi.rcMonitor.right - mi.rcMonitor.left, mh = mi.rcMonitor.bottom - mi.rcMonitor.top;
  const float s = std::clamp(std::max(std::min(mw / 1920.f, mh / 1080.f), (denemeDpi ? denemeDpi : (int)GetDpiForSystem()) / 96.f), 0.5f, 2.4f);
  return std::max(0.5f, std::min(s, std::min((mi.rcWork.bottom - mi.rcWork.top - 24) / yuk, mw * 0.9f / gen)));
}
static bool panelAc(Panel& P, const wchar_t* sinif, WNDPROC islem, const wchar_t* baslik, float gen, float yuk, int renk, PanelCizim ciz,
                    const POINT* kose = nullptr) {
  WNDCLASSW c{};
  if (!GetClassInfoW(ornek, sinif, &c)) {
    c = WNDCLASSW{};
    c.hInstance = ornek;
    c.lpfnWndProc = islem;
    c.lpszClassName = sinif;
    c.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    c.style = CS_DROPSHADOW;
    c.hIcon = LoadIconW(ornek, MAKEINTRESOURCEW(1));
    RegisterClassW(&c);
  }
  POINT f;
  GetCursorPos(&f);
  if (kose) f = *kose;
  MONITORINFO mi{};
  mi.cbSize = sizeof mi;
  GetMonitorInfoW(MonitorFromPoint(f, MONITOR_DEFAULTTOPRIMARY), &mi);
  RECT ca = mi.rcWork;
  P = Panel{};
  P.s = panelOlcek(mi, gen, yuk);
  P.g = pw(P, gen);
  P.y = std::min(pw(P, yuk), (int)(ca.bottom - ca.top) - 16);
  P.renk = renk;
  P.ciz = ciz;
  int x = ca.left + (ca.right - ca.left - P.g) / 2, y = ca.top + (ca.bottom - ca.top - P.y) / 2;
  if (kose) {
    const int b = pw(P, 12);
    x = std::clamp((int)f.x - P.g / 2, (int)ca.left + b, std::max((int)ca.left + b, (int)ca.right - P.g - b));
    y = std::clamp((int)f.y - P.y, (int)ca.top + b, std::max((int)ca.top + b, (int)ca.bottom - P.y - b));
  }
  panelZemin(P, x, y);
  P.bmp = odaYuzey(P.dc, P.g, P.y, &P.px);
  for (HBRUSH* f : {&P.desen, &P.kutuDesen}) {
    HDC dc;
    uint32_t* px = nullptr;
    HBITMAP k = odaYuzey(dc, P.g, P.y, &px);
    memcpy(px, P.zemin.data(), P.zemin.size() * 4);
    if (f == &P.kutuDesen) {
      Gdiplus::Bitmap b(P.g, P.y, P.g * 4, PixelFormat32bppRGB, (BYTE*)px);
      Gdiplus::Graphics g(&b);
      Gdiplus::SolidBrush koyu(GIRDI_KOYU);
      g.FillRectangle(&koyu, 0, 0, P.g, P.y);
    }
    GdiFlush();
    DeleteDC(dc);
    *f = CreatePatternBrush(k);
    DeleteObject(k);
  }
  P.yazi = CreateFontW(-pw(P, 22), 0, 0, 0, FW_LIGHT, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, L"Segoe UI Light");
  P.metin = CreateFontW(-pyazi(P, 16), 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, L"Segoe UI");
  // opened from a room: the room owns it, so that it stays above the room and goes back with it; without an owner it is above everything. It is let go before the room is destroyed (odaPanelBirak).
  // The window of a site's request belongs to no room: it comes while the user is in the browser
  const HWND sahip = wcscmp(sinif, L"JJKapi") && odaOnde() ? ozPencere : nullptr;
  P.p = CreateWindowExW(WS_EX_CONTROLPARENT | (sahip ? 0 : WS_EX_TOPMOST) | (denemeKay ? WS_EX_TOOLWINDOW : WS_EX_APPWINDOW) | WS_EX_LAYERED, sinif, baslik, WS_POPUP | WS_CLIPCHILDREN,
                        x + denemeKay, y, P.g, P.y, sahip, nullptr, ornek, nullptr);
  if (P.p) SetLayeredWindowAttributes(P.p, 0, 255, LWA_ALPHA);
  if (!P.p) {
    panelKapat(P);
    return false;
  }
  return true;
}
static void panelGoster(Panel& P) {
  if (denemeKay) ShowWindow(P.p, SW_SHOWNA);
  else {
    ShowWindow(P.p, SW_SHOW);
    SetForegroundWindow(P.p);
  }
}
// on top: thin line + small spaced text, below it a large thin title (made smaller if it does not fit)
static void panelBaslik(Panel& P, Gdiplus::Graphics& g, const std::wstring& ust, const std::wstring& baslik) {
  Gdiplus::FontFamily aile(L"Segoe UI"), hafif(L"Segoe UI Light");
  const float* c = R4[P.renk];
  Gdiplus::Pen v(Gdiplus::Color(255, (BYTE)(c[0] + (255 - c[0]) * 0.55f), (BYTE)(c[1] + (255 - c[1]) * 0.55f), (BYTE)(c[2] + (255 - c[2]) * 0.55f)),
                 1.f);
  Gdiplus::SolidBrush soluk(Gdiplus::Color(224, 255, 255, 255)), beyaz(Gdiplus::Color(255, 255, 255, 255));
  Gdiplus::Font fRenk(&aile, (float)pyazi(P, 13), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  g.DrawLine(&v, (float)pw(P, 56), (float)pw(P, 58), (float)pw(P, 96), (float)pw(P, 58));
  aralikliYaz(g, ust, fRenk, (float)pw(P, 110), (float)pw(P, 49), pw(P, 34) / 10.f, soluk);
  float boy = (float)pw(P, 46);
  {
    Gdiplus::Font f0(&hafif, boy, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
    Gdiplus::RectF olcu;
    g.MeasureString(baslik.c_str(), -1, &f0, Gdiplus::PointF(0, 0), &olcu);
    float sigan = (float)(P.g - pw(P, 100));
    if (olcu.Width > sigan) boy *= sigan / olcu.Width;
  }
  Gdiplus::Font fB(&hafif, boy, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  g.DrawString(baslik.c_str(), -1, &fB, Gdiplus::PointF((float)pw(P, 49), (float)pw(P, 74)), &beyaz);
}
static void panelEtiket(Panel& P, Gdiplus::Graphics& g, const std::wstring& yazi, float y) {
  Gdiplus::FontFamily aile(L"Segoe UI");
  Gdiplus::Font f(&aile, (float)pyazi(P, 12), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  Gdiplus::SolidBrush b(Gdiplus::Color(224, 255, 255, 255));
  aralikliYaz(g, yazi, f, (float)pw(P, 56), (float)pw(P, y), pw(P, 16) / 10.f, b);
}
static void panelGirdiKutu(Panel& P, Gdiplus::Graphics& g, float x0, float x1, float y) { // as in the rooms
  girdiKutusu(g, Gdiplus::RectF((float)pw(P, x0), (float)pw(P, y), (float)pw(P, x1 - x0), (float)pw(P, 42)), (float)pw(P, 10));
}
