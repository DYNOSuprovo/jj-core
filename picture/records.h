// ---------------------------------------------------------------- real records: read from the node and tied to the tips
// Source (all of it public): /name-list (valid names), "bakiye" in /status (accounts that hold JJ), zarf and mailSayisi (the NUMBER of messages and mails kept),
// /pending (payments waiting for a block: gon -> al). Messages and mail have no persons, only a number.
static uint32_t kayitOzet(const std::string& k) {
  uint32_t h = 2166136261u;
  for (unsigned char c : k) {
    h ^= c;
    h *= 16777619u;
  }
  return h;
} // FNV-1a
static std::wstring jjYaz(long long birim) {
  const bool en = ingilizce;
  std::wstring tam = std::to_wstring(birim / 100000000);
  for (int i = (int)tam.size() - 3; i > 0; i -= 3) tam.insert((size_t)i, en ? L"," : L".");
  wchar_t t[80];
  swprintf(t, 80, en ? L"%s.%02lld JJ" : L"%s,%02lld JJ", tam.c_str(), (birim % 100000000) / 1000000);
  return t;
}
// waiting transactions (waiting for a block): each becomes a real event. Tips: from = the amber tip of the sending account;
// to = for a payment or a hand-over the tip of the receiving account, for buying a name the violet tip of that name; other kinds (probe, bond) have none.
static void islemOku(std::map<std::string, bool>& gorulenTx, bool ilk, std::vector<KayitOlay>& olay) {
  if (agBekleyen <= 0 || uclar.empty()) return;
  auto ucSec = [&](int renk, const std::string& k) {
    const std::vector<int>& l = renkUclari[renk];
    return l.empty() || k.empty() ? -1 : l[kayitOzet(k) % l.size()];
  };
  for (const std::string& o : jsonDizi(agIstek(L"GET", L"/pending", ""))) {
    if (o[0] != '{') continue;
    std::string imza = jsonCoz(jsonAlan(o, 0, "imza"));
    if (imza.empty() || gorulenTx.count(imza)) continue;
    gorulenTx[imza] = true;
    if (ilk) continue;
    std::string tur = jsonCoz(jsonAlan(o, 0, "tur"));
    int a = ucSec(0, jsonCoz(jsonAlan(o, 0, "gon"))), b = -1;
    if (tur == "para" || tur == "devir") b = ucSec(0, jsonCoz(jsonAlan(o, 0, "al")));
    else if (tur == "isim") b = ucSec(3, jsonCoz(jsonAlan(o, 0, "isim")));
    if (a >= 0) olay.push_back({a, b});
  }
  if (gorulenTx.size() > 4000) gorulenTx.clear();
}
static std::vector<int> kayitSira[4]; // in the colours that count (messages, mail) the fixed order in which the tips light up
static void kayitOku(std::map<std::string, bool>& gorulenIsim, std::map<std::string, bool>& gorulenTx, bool ilk) {
  if (uclar.empty()) return;
  for (int r = 1; r <= 2; r++)
    if (kayitSira[r].empty()) {
      kayitSira[r] = renkUclari[r];
      std::sort(kayitSira[r].begin(), kayitSira[r].end(),
                [](int a, int b) { return kayitOzet(std::to_string(a) + "/sira") < kayitOzet(std::to_string(b) + "/sira"); });
    }
  std::vector<CanliUc> yeni[4];
  std::vector<int> parla;
  std::vector<KayitOlay> odeme;
  auto ucSec = [&](int renk, const std::string& k) {
    const std::vector<int>& l = renkUclari[renk];
    return l.empty() || k.empty() ? -1 : l[kayitOzet(k) % l.size()];
  };
  std::map<int, size_t> yer[4]; // tip -> its place in yeni
  auto ekle = [&](int renk, int uc, const std::wstring& yazi) {
    if (uc < 0) return;
    const auto o = yer[renk].emplace(uc, yeni[renk].size());
    if (o.second) yeni[renk].push_back({uc, yazi});
    else if (std::wstring& y = yeni[renk][o.first->second].yazi; y.size() < 90) y += L"   ·   " + yazi;
  };
  {
    if (gorulenIsim.size() > 200000) gorulenIsim.clear();
    for (const std::string& x : jsonDizi(agIstek(L"GET", L"/name-list", ""))) { // names (violet)
      const std::string ad = jsonCoz(x);
      if (!isimMi(ad)) continue;
      const int uc = ucSec(3, ad);
      ekle(3, uc, genis(ad) + L".jj");
      if (gorulenIsim.emplace(ad, true).second && !ilk && uc >= 0 && parla.size() < 200) {
        parla.push_back(uc);
        gunluk("agdan yeni isim");
      }
    }
  }
  {
    const std::string b = jsonAlan(agIstek(L"GET", L"/status", ""), 0, "bakiye");
    std::string odul;
    {
      std::lock_guard<std::mutex> k(agKilit);
      odul = agOdul;
    } // accounts that hold JJ (amber)
    for (const auto& x : jsonAlanlar(b))
      if (const long long m = jsonTam(x.second); m > 0)
        ekle(0, ucSec(0, x.first),
             (x.first == odul ? std::wstring(D(L"Bu düğümün kazma cüzdanı   ·   ")) : std::wstring(D(L"JJ tutan bir hesap   ·   "))) + jjYaz(m));
  }
  {
    const wchar_t* ne[2] = {D(L"mesaj"), D(L"mail")};
    int sayi[2] = {agZarf.load(), agMail.load()}; // messages and mail kept: only the number (turquoise, green)
    for (int k = 0; k < 2; k++) {
      const std::vector<int>& sira = kayitSira[k + 1];
      if (sira.empty() || sayi[k] <= 0) continue;
      int birim = 1;
      while (sayi[k] / birim > (int)(sira.size() * 0.6)) birim *= 10;
      int yanan = std::max(1, sayi[k] / birim);
      wchar_t t[200];
      if (birim > 1) swprintf(t, 200, D(L"Ağda duran %s sayısı: %d   ·   her parlak uç %d %s"), ne[k], sayi[k], birim, ne[k]);
      else swprintf(t, 200, D(L"Ağda duran %s sayısı: %d   ·   her parlak uç bir %s"), ne[k], sayi[k], ne[k]);
      for (int i = 0; i < yanan && i < (int)sira.size(); i++) yeni[k + 1].push_back({sira[(size_t)i], t});
    }
  }
  islemOku(gorulenTx, ilk, odeme);
  // Computers working on the network: this node and those it has an answer from (/live). Only the own node is asked; the picture itself speaks to no other computer.
  if (agVar) agDugum = 1 + jsonAdet(jsonAlan(agIstek(L"GET", L"/live", ""), 0, "answering"));
  std::lock_guard<std::mutex> kl(kayitKilit);
  for (int r = 0; r < 4; r++) canliUc[r].swap(yeni[r]);
  yeniParlayan.insert(yeniParlayan.end(), parla.begin(), parla.end());
  kayitOlaylar.insert(kayitOlaylar.end(), odeme.begin(), odeme.end());
}
// moving over the picture: when the mouse comes to the tip of a real record a small passing window says what it is (nothing is written on the picture)
static HWND ipucuPencere = nullptr;
static std::wstring ipucuYazi;
static int ipucuUc = -1;
static LRESULT CALLBACK ipucuIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  if (m == WM_PAINT) {
    PAINTSTRUCT p;
    HDC dc = BeginPaint(h, &p);
    RECT r;
    GetClientRect(h, &r);
    HBRUSH f = CreateSolidBrush(RGB(20, 10, 40));
    FillRect(dc, &r, f);
    DeleteObject(f);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, RGB(245, 239, 225));
    HGDIOBJ e = SelectObject(dc, yaziTipi());
    DrawTextW(dc, ipucuYazi.c_str(), -1, &r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(dc, e);
    EndPaint(h, &p);
    return 0;
  }
  if (m == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
  return DefWindowProcW(h, m, w, l);
}
static void resimUcBak(int mx, int my) { // mx < 0: the mouse has left the picture or the picture is being moved; the text is hidden
  int en = -1;
  float enUz = 13.f * 13.f;
  std::wstring yazi;
  if (mx >= 0 && agDugum > 0 && fabsf(hypotf(mx - ox, my - oy) - JJGEN * 1.05f * ol) < 9) {
    wchar_t t[120];
    swprintf(t, 120, D(L"Ağda çalışan bilgisayar: %d   ·   biri bu bilgisayar"), agDugum.load());
    en = 1000000;
    yazi = t;
  } else if (mx >= 0) {
    std::lock_guard<std::mutex> kl(kayitKilit);
    for (int r = 0; r < 4; r++)
      for (const CanliUc& cu : canliUc[r]) {
        const Uc& u = uclar[cu.uc];
        float dx = X(u.x) - mx, dy = Y(u.y) - my, u2 = dx * dx + dy * dy;
        if (u2 < enUz) {
          enUz = u2;
          en = cu.uc;
          yazi = yabanci(cu.yazi);
        }
      }
  }
  if (en < 0) {
    if (ipucuPencere && ipucuUc >= 0) ShowWindow(ipucuPencere, SW_HIDE);
    ipucuUc = -1;
    return;
  }
  if (en == ipucuUc) return;
  ipucuUc = en;
  ipucuYazi = yazi;
  if (!ipucuPencere) {
    WNDCLASSW c{};
    c.hInstance = ornek;
    c.lpfnWndProc = korunan<ipucuIslem>;
    c.lpszClassName = L"JJIpucu";
    RegisterClassW(&c);
    ipucuPencere = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED, L"JJIpucu", L"", WS_POPUP,
                                   0, 0, 10, 10, nullptr, nullptr, ornek, nullptr);
    SetLayeredWindowAttributes(ipucuPencere, 0, 238, LWA_ALPHA);
  }
  HDC dc = GetDC(ipucuPencere);
  HGDIOBJ e = SelectObject(dc, yaziTipi());
  SIZE b{};
  GetTextExtentPoint32W(dc, yazi.c_str(), (int)yazi.size(), &b);
  SelectObject(dc, e);
  ReleaseDC(ipucuPencere, dc);
  int g = b.cx + olc(26), y = b.cy + olc(14);
  POINT p;
  GetCursorPos(&p);
  SetWindowRgn(ipucuPencere, CreateRoundRectRgn(0, 0, g + 1, y + 1, olc(12), olc(12)), FALSE);
  SetWindowPos(ipucuPencere, HWND_TOPMOST, p.x + olc(14), p.y - y - olc(10), g, y, SWP_NOACTIVATE | SWP_SHOWWINDOW);
  InvalidateRect(ipucuPencere, nullptr, TRUE);
}
static void kayitDongu() { // records are read every four seconds, waiting transactions every second
  std::map<std::string, bool> gi, gt;
  bool ilk = true;
  while (calisiyor) {
    if (agVar && !uclar.empty()) {
      kayitOku(gi, gt, ilk);
      ilk = false;
    }
    for (int k = 0; k < 4 && calisiyor; k++) {
      for (int i = 0; i < 10 && calisiyor; i++)
        Sleep(100); // transactions are read every second (so that none is missed between blocks), the other records every four
      if (k < 3 && agVar && !ilk && agBekleyen > 0) {
        std::vector<KayitOlay> o;
        islemOku(gt, false, o);
        if (!o.empty()) {
          std::lock_guard<std::mutex> kl(kayitKilit);
          kayitOlaylar.insert(kayitOlaylar.end(), o.begin(), o.end());
        }
      }
    }
  }
}
