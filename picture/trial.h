// check build: writes the image of a window into a file (it opens outside the screen and does not come to the front)
static void panelGoruntu(HWND p, const std::wstring& png) {
  MSG m;
  DWORD bit = GetTickCount() + 500;
  while (GetTickCount() < bit) {
    while (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) {
      TranslateMessage(&m);
      DispatchMessageW(&m);
    }
    Sleep(10);
  }
  RECT r;
  GetWindowRect(p, &r);
  int g = r.right - r.left, y = r.bottom - r.top;
  HDC ek = GetDC(nullptr), b = CreateCompatibleDC(ek);
  HBITMAP bm = CreateCompatibleBitmap(ek, g, y);
  HGDIOBJ es = SelectObject(b, bm);
  PrintWindow(p, b, 2);
  SelectObject(b, es);
  {
    Gdiplus::Bitmap gb(bm, nullptr);
    CLSID c = pngKodlayici();
    gb.Save(png.c_str(), &c);
  }
  DeleteDC(b);
  DeleteObject(bm);
  ReleaseDC(nullptr, ek);
}
// check build: opens the wallet window with sample text in the fields (does not touch a real wallet). --kapi-pencere-tur bitti: as after the setup
static int pencereDene(const std::wstring& png) {
  denemeKay = 30000;
  if (agKapi) surekli("ag", agDongu);
  for (int i = 0; i < 40 && agKapi && !agSoruldu; i++) Sleep(50);
  if (!agVar) {
    agAgiVar = true;
    agAgi = "ornek-ag";
    if (denemeKasa.empty()) denemeKasa = L"C:\\ornek\\yok.json";
  }
  kasaPenceresiAc();
  if (!kasaPencere) return 1;
  if (kapiPngTur == L"kelime" || kapiPngTur == L"sina" || kapiPngTur == L"parola") {
    kasaKelime =
        "abandon ability able about above absent absorb abstract absurd abuse access accident account accuse achieve acid acoustic acquire across act action actor actress actual";
    if (kapiPngTur == L"kelime") kasaAdim(1);
    else if (kapiPngTur == L"sina") {
      sinaSor();
      SetWindowTextW(kS[0], L"abandon");
    } else {
      kasaAdim(3);
      SetWindowTextW(kP1, L"deneme 123");
    }
    panelGoruntu(kasaPencere, png);
    DestroyWindow(kasaPencere);
    return 0;
  }
  if (kapiPngTur == L"sec") {
    panelGoruntu(kasaPencere, png);
    DestroyWindow(kasaPencere);
    return 0;
  }
  kasaAdim(4);
  if (kapiPngTur == L"birak" || kapiPngTur == L"klasor") { // check build: as if a file (or folder) had been dropped on the window
    std::wstring yol = kapiPngTur == L"klasor" ? programKlasoru() : png + L".ornek.txt";
    if (kapiPngTur == L"birak") {
      FILE* f = _wfopen(yol.c_str(), L"w");
      if (f) {
        fputs("ornek dosya, gercek kelime yok\n", f);
        fclose(f);
      }
    }
    HGLOBAL hg = GlobalAlloc(GHND, sizeof(DROPFILES) + (yol.size() + 2) * sizeof(wchar_t));
    DROPFILES* df = (DROPFILES*)GlobalLock(hg);
    df->pFiles = sizeof(DROPFILES);
    df->fWide = TRUE;
    memcpy((BYTE*)df + sizeof(DROPFILES), yol.c_str(), yol.size() * sizeof(wchar_t));
    GlobalUnlock(hg);
    SendMessageW(kasaPencere, WM_DROPFILES, (WPARAM)hg, 0);
    if (kapiPngTur == L"birak") {
      SetWindowTextW(kP1, L"deneme 123");
      SetWindowTextW(kP2, L"deneme 123");
      kasaDurum();
    }
  } else if (kapiPngTur == L"bitti")
    kasaBittiGoster(
        L"Kasan hazır: C:\\ornek\\JJ\\cuzdan.json\r\nJJ adresin (Ana hesap): jj1qornekadresyalnizdenemeicindir00000000000000000000000000000");
  else {
    SetWindowTextW(kDosya, L"C:\\ornek\\kelimeler.txt");
    SetWindowTextW(kP1, L"deneme 12");
    SetWindowTextW(kP2, L"deneme 1");
    kasaDurum();
    if (kapiPngTur == L"goster") SendMessageW(kasaPencere, WM_COMMAND, MAKEWPARAM(K_GOSTER, BN_CLICKED), (LPARAM)kGoster);
  }
  panelGoruntu(kasaPencere, png);
  DestroyWindow(kasaPencere);
  return 0;
}
// check build: opens the confirm window with a sample request (touches neither node nor wallet). --kapi-pencere-tur ode | imzala | kimlik | oku | uzun
static int kapiPencereDene(const std::wstring& png) {
  denemeKay = 30000;
  {
    std::lock_guard<std::mutex> kl(kapiKilit);
    KapiIstek& k = kapiSiradaki; // a site's request has only these fields (gateway.h)
    k = KapiIstek{};
    k.no = "deneme";
    k.yer = simdikiKasa();
    k.yer.ag = "a-network-with-a-name-of-32-test"; // as long as a name can be
    k.yer.belli = k.yer.deneme = true;
    k.hesapAdresi = "jj1qpzry9x8gf2tvdw0s3jn54khce6mua7lqpzry9x8gf2tvdw0s3jn54kh";
    k.site = "mektup.jj";
    k.tur = kapiPngTur == L"ode" || kapiPngTur == L"imzala" || kapiPngTur == L"kimlik" ? dar(kapiPngTur) : kapiPngTur == L"oku" ? "mail-oku" : "mail-gonder";
    if (k.tur == "ode") k.site = "pazar.jj", k.kime = "ornek.jj", k.miktar = "12.5";
    else if (k.tur == "imzala") k.site = "defter.jj", k.metin = "defter.jj giriş\nkod: 4f9a12c7";
    else if (k.tur == "kimlik") k.site = "pazar.jj";
    else if (k.tur == "mail-gonder" && kapiPngTur != L"adres") {
      k.kime = "ornek.jj";
      k.adres = "jj1qpzry9x8gf2tvdw0s3jn54khce6mua7lqpzry9x8gf2tvdw0s3jn54kh";
      if (kapiPngTur == L"uzun") {
        k.konu = "Uzun bir mail";
        for (int i = 1; i <= 30; i++) k.metin += std::to_string(i) + ". satir: deneme metni, kaydirma denetimi icin.\n";
      } else k.konu = "Yarınki toplantı", k.metin = "Merhaba,\nyarın saat onda görüşelim mi?";
    }
    if (kapiPngTur == L"adres") { // a site without a name asks for a payment to an address, with a long subject: nothing is cut
      k.site = k.adres = "jj1qpzry9x8gf2tvdw0s3jn54khce6mua7lqpzry9x8gf2tvdw0s3jn54kh";
      k.kime = k.adres;
      k.konu = "Bu konu bir satira sigmayacak kadar uzun yazildi ve en sonunda onemli bir sey var: borc";
      k.metin = "Merhaba";
    }
  }
  kapiPenceresiAc();
  if (!kapiPencere) return 1;
  // the yes is off when the window comes up, whatever is pressed, and on a second later
  if (IsWindowEnabled(kapiIzin)) return 3;
  SendMessageW(kapiPencere, WM_COMMAND, KP_IZIN, 0);
  if (!kapiPencere || kapiSoylendi) return 3;
  const ULONGLONG acildi = GetTickCount64();
  for (MSG m; !IsWindowEnabled(kapiIzin);) {
    if (GetTickCount64() - acildi > 5000) return 4;
    if (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) DispatchMessageW(&m);
    else Sleep(10);
  }
  if (GetTickCount64() - acildi < 900) return 3;
  if (kapiPngTur == L"uzun" && kapiMetin) {
    SendMessageW(kapiMetin, WM_MOUSEWHEEL, MAKEWPARAM(0, -240), 0);
    FILE* f = _wfopen((png + L".txt").c_str(), L"w");
    if (f) {
      fprintf(f, "tasiyor %d, tekerlekten sonra ilk gorunen satir %d\n", (int)kY.tasiyor, (int)SendMessageW(kapiMetin, EM_GETFIRSTVISIBLELINE, 0, 0));
      fclose(f);
    }
  }
  if (kapiParola)
    for (wchar_t ch : std::wstring(L"deneme parolasi")) SendMessageW(kapiParola, WM_CHAR, ch, 0);
  panelGoruntu(kapiPencere, png);
  DestroyWindow(kapiPencere);
  return 0;
}

// ---------------------------------------------------------------- one frame without a window (check build)
static int odemeDene = 0;
static int gezW = 0, gezH = 0;
static float bakU = 0, bakV = 0,
             onizleOlcek = 0; // check build: size of the view · the point looked at (units from the core) · the scale the preview was drawn at
static void koyuZemin(uint32_t* p, size_t n) {
  for (size_t i = 0; i < n; i++) {
    uint32_t v = p[i], k = 255 - (v >> 24);
    p[i] = 0xFF000000u | ((((v >> 16) & 255) + 22 * k / 255) << 16) | ((((v >> 8) & 255) + 21 * k / 255) << 8) | ((v & 255) + 28 * k / 255);
  }
} // a dark ground in place of the curtain in images of the check build
static int kareModu(const std::wstring& yol, float sure) {
  auto bak = [&]() {
    if (gezW > 0) {
      gorusKirp = true;
      gorusEkran = RECT{0, 0, gezW, gezH};
      merkezX = gezW / 2 - (int)lroundf(bakU * ol);
      merkezY = gezH / 2 - (int)lroundf(bakV * ol);
    }
    boyutHesapla();
  };
  if (onizleOlcek > 0) {
    float hedef = ol;
    ol = onizleOlcek;
    bak();
    sabitCiz();
    keskinBuf.swap(sabit);
    kPW = PW;
    kPH = PH;
    kOl = ol;
    kOx = ox;
    kOy = oy;
    ol = hedef;
  } // check build: preview from a layer drawn at another scale
  bak();
  std::vector<uint32_t> yuzey((size_t)PW * PH);
  piksel = yuzey.data();
  double t0 = simdiMs();
  if (onizleOlcek > 0) onizleCiz();
  else sabitCiz();
  double sabitMs = simdiMs() - t0;
  t0 = simdiMs();
  if (ol <= 1.0f && onizleOlcek <= 0) dalgaKur();
  double dalgaMs = simdiMs() - t0;
  {
    std::map<std::string, bool> g1, g2;
    kayitOku(g1, g2, true);
  }
  double z = 0, toplam = 0;
  int adet = 0;
  bool ilk = true;
  if (odemeDene) agVar = true; // check build: no made-up events, only the way of real transactions
  for (; z < sure * 1000; z += 33.333) {
    if (ilk && z >= 600) {
      ilk = false;
      if (!odemeDene) blokCikti();
    }
    if (odemeDene > 0 && z >= 100) {
      odemeDene = -1;
      int a = renkUclari[0][3 % renkUclari[0].size()], b = renkUclari[0][renkUclari[0].size() / 2];
      {
        std::lock_guard<std::mutex> kl(kayitKilit);
        if (canliUc[0].size() >= 2) {
          a = canliUc[0][0].uc;
          b = canliUc[0][1].uc;
        }
        kayitOlaylar.push_back({a, b});
      }
    } // check build: a payment between the tips of two accounts
    olaylar(0.033333f);
    double k0 = simdiMs();
    kareCiz(z, 0.033333f, adet == 0);
    onceki = kirli;
    toplam += simdiMs() - k0;
    adet++;
  }
  CLSID png = pngKodlayici();
  if (gezW > 0 && ol > 1.0f) koyuZemin(piksel, (size_t)PW * PH);
  {
    Gdiplus::Bitmap b(PW, PH, PW * 4, PixelFormat32bppPARGB, (BYTE*)piksel);
    b.Save(yol.c_str(), &png);
  }
  FILE* f = _wfopen((yol + L".txt").c_str(), L"w");
  if (f) {
    fprintf(f, "dal %d · uc %d · bag %d · logo kademe %d\n", (int)dallar.size(), (int)uclar.size(), (int)baglar.size(), (int)logo.size());
    fprintf(f, "ilk uc %.1f %.1f r %.2f · son uc %.1f %.1f r %.2f\n", uclar[0].x, uclar[0].y, uclar[0].r, uclar.back().x, uclar.back().y,
            uclar.back().r);
    fprintf(f, "sinir x %.0f..%.0f y %.0f..%.0f en uzak %.1f\n", enSol, enSag, enUst, enAlt, enUzak);
    fprintf(f, "yuzey %dx%d · olcek %.3f · duran katman %.0f ms · dalga %.0f ms · kare ortalama %.2f ms (%d kare)\n", PW, PH, ol, sabitMs, dalgaMs,
            toplam / std::max(1, adet), adet);
    fprintf(f, "blok %d · islem %d · mesaj %d · parca %d\n", blok, islemSayisi, mesajSayisi, (int)parcalar.size());
    fclose(f);
  }
  return 0;
}

// check build (--izle <sec>): watches the node without a window the way the real program does; events go to the log (--gunluk), the last frame to the file of --sonuc
static int izle(int sn, const std::wstring& png) {
  boyutHesapla();
  std::vector<uint32_t> yuzey((size_t)PW * PH);
  piksel = yuzey.data();
  sabitCiz();
  if (ol <= 1.0f) dalgaKur();
  surekli("ag", agDongu);
  surekli("kayitlar", kayitDongu);
  double bas = simdiMs(), son = bas;
  bool ilk = true;
  int sBlok = -1;
  bool sCanli = false, sVar = false;
  while (simdiMs() - bas < sn * 1000.0) {
    double z = simdiMs();
    float dt = (float)std::min(100.0, z - son) / 1000;
    son = z;
    olaylar(dt);
    kareCiz(z, dt, ilk);
    onceki = kirli;
    ilk = false;
    if (blok != sBlok || canli != sCanli || agVar != sVar) {
      sBlok = blok;
      sCanli = canli;
      sVar = agVar;
      std::string o;
      {
        std::lock_guard<std::mutex> k(agKilit);
        o = agOdulAdres;
      }
      size_t u[4];
      {
        std::lock_guard<std::mutex> k(kayitKilit);
        for (int r = 0; r < 4; r++) u[r] = canliUc[r].size();
      }
      gunluk(
          "izle: %s · dugum %s · blok %d · basilan %d JJ · kesinlesen %d · bekleyen %d · mesaj %d · mail %d · kutu %d · bulunan %d · bilgisayar %d · kazma cuzdani %s %.8f JJ · uclar %d/%d/%d/%d",
          canli ? "CANLI" : "taklit", agVar ? "cevap veriyor" : "cevap vermiyor", blok, basilan, agKilitBoy.load(), agBekleyen.load(), agZarf.load(),
          agMail.load(), agKutu.load(), agKazdigi.load(), agDugum.load(), o.c_str(), agBakiye / 1e8, (int)u[0], (int)u[1], (int)u[2], (int)u[3]);
    }
    Sleep(33);
  }
  calisiyor = false;
  Sleep(1500);
  if (!png.empty()) {
    CLSID c = pngKodlayici();
    Gdiplus::Bitmap b(PW, PH, PW * 4, PixelFormat32bppPARGB, (BYTE*)piksel);
    b.Save(png.c_str(), &c);
  }
  gunluk("izle: bitti · islem %d · mesaj %d · mail %d · site ve isim %d", islemSayisi, mesajSayisi, mailSayisi, siteSayisi);
  return 0;
}
// check build: the way of the real window (wheel, dragging, preview, sharp drawing, curtain) outside the screen; image and times at every stop are written
static int gezginDene(const std::wstring& png, float olcek) {
  denetim = true;
  gorusKirp = true;
  const int W = gezW > 0 ? gezW : 1920, H = gezH > 0 ? gezH : 1080, K = 30000;
  gorusEkran = RECT{K, 0, K + W, H};
  merkezX = K + W / 2;
  merkezY = H / 2;
  ol = hedefOl = olcek > 0 ? olcek : 0.5f;
  {
    std::map<std::string, bool> g1, g2;
    kayitOku(g1, g2, true);
  }
  WNDCLASSW s{};
  s.hInstance = ornek;
  s.lpfnWndProc = korunan<anaIslem>;
  s.lpszClassName = L"JJYasayanResimDeneme";
  RegisterClassW(&s);
  ana = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, s.lpszClassName, L"JJ", WS_POPUP, K, 0, 16, 16, nullptr, nullptr, ornek,
                        nullptr);
  boyutKur();
  sonKare = simdiMs();
  kare();
  ShowWindow(ana, SW_SHOWNOACTIVATE);
  yerineOtur();
  FILE* f = _wfopen((png + L".txt").c_str(), L"w");
  CLSID kod = pngKodlayici();
  int durak = 0, n = 0;
  double top = 0, enU = 0, ikinci = 0;
  auto dondur = [&](int ms, const char* ad) { // works frame by frame for ms; if a name is given it writes the times of the frames up to then
    double bit = simdiMs() + ms;
    MSG m;
    while (simdiMs() < bit) {
      while (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
      }
      double k0 = simdiMs();
      kare();
      double d = simdiMs() - k0;
      top += d;
      n++;
      if (d > enU) {
        ikinci = enU;
        enU = d;
      } else if (d > ikinci) ikinci = d;
      if (33 - d > 1) Sleep((DWORD)(33 - d));
    }
    if (ad && f) {
      fprintf(
          f,
          "%-22s olcek %.3f · yuzey %dx%d · cekirdek %d,%d · %d kare: ortalama %.1f ms, en uzun %.0f ms, ikinci %.0f ms · son keskin cizim %.0f ms · onizleme %s · perde %s\n",
          ad, ol, PW, PH, merkezX - K, merkezY, n, top / std::max(1, n), enU, ikinci, sonKeskinMs, onizleme ? "acik" : "kapali",
          perde && IsWindowVisible(perde) ? "acik" : "kapali");
      n = 0;
      top = enU = ikinci = 0;
    }
  };
  auto kaydet = [&]() {
    std::vector<uint32_t> g(piksel, piksel + (size_t)PW * PH);
    if (ol > 1.0f) koyuZemin(g.data(), g.size());
    Gdiplus::Bitmap b(PW, PH, PW * 4, PixelFormat32bppPARGB, (BYTE*)g.data());
    wchar_t ad[16];
    swprintf(ad, 16, L"-%d.png", ++durak);
    b.Save((png + ad).c_str(), &kod);
  };
  auto teker = [&](int adet, int x, int y) {
    for (int i = 0; i < abs(adet); i++) {
      SendMessageW(ana, WM_MOUSEWHEEL, MAKEWPARAM(0, adet > 0 ? 120 : -120), MAKELPARAM(K + x, y));
      dondur(40, nullptr);
    }
  };
  auto surukle = [&](int x0, int y0, int dx, int dy) {
    RECT r;
    GetWindowRect(ana, &r);
    SendMessageW(ana, WM_LBUTTONDOWN, 0, MAKELPARAM(K + x0 - r.left, y0 - r.top));
    for (int i = 1; i <= 14; i++) {
      GetWindowRect(ana, &r);
      SendMessageW(ana, WM_MOUSEMOVE, MK_LBUTTON, MAKELPARAM(K + x0 + dx * i / 14 - r.left, y0 + dy * i / 14 - r.top));
      dondur(33, nullptr);
    }
    GetWindowRect(ana, &r);
    SendMessageW(ana, WM_LBUTTONUP, 0, MAKELPARAM(K + x0 + dx - r.left, y0 + dy - r.top));
  };
  dondur(400, "baslangic");
  kaydet();
  teker(8, W * 7 / 10, H * 3 / 10);
  dondur(60, "8 adim (gecis)");
  kaydet();
  dondur(700, "8 adim (duruldu)");
  kaydet();
  teker(8, W * 7 / 10, H * 3 / 10);
  dondur(60, "16 adim (gecis)");
  kaydet();
  dondur(700, "16 adim (duruldu)");
  kaydet();
  surukle(W / 2, H / 2, -420, 260);
  dondur(60, "surukleme (gecis)");
  kaydet();
  dondur(600, "surukleme (duruldu)");
  kaydet();
  teker(6, W / 2, H / 2);
  dondur(700, "en derin");
  kaydet();
  if (perde && f) { // empty place (curtain): do wheel and dragging reach the picture, does a click open a room (it must not)
    float o0 = hedefOl;
    SendMessageW(perde, WM_MOUSEWHEEL, MAKEWPARAM(0, -120), MAKELPARAM(K + 100, 100));
    dondur(500, "perdeden tekerlek");
    fprintf(f, "  perdeden tekerlek: hedef olcek %.3f -> %.3f\n", o0, hedefOl);
    int mx0 = merkezX;
    SendMessageW(perde, WM_LBUTTONDOWN, 0, MAKELPARAM(300, 300));
    RECT r;
    for (int i = 1; i <= 6; i++) {
      GetWindowRect(ana, &r);
      SendMessageW(ana, WM_MOUSEMOVE, MK_LBUTTON, MAKELPARAM(K + 300 + 20 * i - r.left, 300 - r.top));
      dondur(33, nullptr);
    }
    GetWindowRect(ana, &r);
    SendMessageW(ana, WM_LBUTTONUP, 0, MAKELPARAM(K + 420 - r.left, 300 - r.top));
    dondur(400, "perdeden surukleme");
    fprintf(f, "  perdeden surukleme: cekirdek %d piksel kaydi\n", merkezX - mx0);
    SendMessageW(perde, WM_LBUTTONDOWN, 0, MAKELPARAM(300, 300));
    GetWindowRect(ana, &r);
    SendMessageW(ana, WM_LBUTTONUP, 0, MAKELPARAM(K + 300 - r.left, 300 - r.top));
    dondur(200, nullptr);
    fprintf(f, "  perdeye tiklama: oda %s\n", ozPencere || sahne ? "ACILDI (hata)" : "acilmadi");
  }
  surukle(W / 2, H / 2, 380, -240);
  dondur(600, "derinde surukleme");
  kaydet();
  teker(-32, W / 2, H / 2);
  dondur(900, "geri kucultme");
  kaydet();
  if (f) fclose(f);
  return 0;
}
