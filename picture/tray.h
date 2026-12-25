// ---------------------------------------------------------------- closing: if the node this picture started is running the user is asked what to do with it. A node somebody else started is not touched
enum { KP_KALSIN = 471, KP_DURSUN, KP_VAZGEC, KP_BIRAK };
static Panel kapanPan;
static HWND kapanPencere = nullptr;
static std::wstring kapanKlasor, kapanDurum;
static std::wstring kapanAd = L"JJ"; // the node that is asked about: its folder, its port, and what its network is called
static int kapanKapi = 0;
static bool pencereAcik() {
  return ozPencere || kasaPan.p || kapiPan.p || ucretPan.p || onayPan.p || durumPan.p || sorPan.p || kapanPan.p || takasPan.p;
} // the language does not change while it is open: half of it would stay in the old one
// ---------------------------------------------------------------- the window of the icon in the notification area: what the right-click menu does, as a plain list. Closes on a click elsewhere or with Esc.
static Panel tepsiPan;
static HWND tepsiPencere = nullptr;
static DWORD tepsiKapandi = 0;
static POINT tepsiKose{0, 0};
enum { KT_BAS = 600 }; // KT_BAS + the number in menuYap
struct TepsiSatir {
  int is, tur;
  std::wstring yazi;
  bool ayrac;
};
static std::vector<TepsiSatir> tepsiSatirlari() {
  int notlar;
  {
    std::lock_guard<std::mutex> k(agKilit);
    notlar = (int)agNotlar.size();
  }
  auto ac = [](bool a) { return a ? 6 : 5; };
  std::vector<TepsiSatir> s;
  s.push_back({20, 10, D(L"Cüzdan ve kazma"), false});
  auto yeni = [](int n) {
    const int k = yeniKutu[n];
    return k > 0 ? L"\t" + std::to_wstring(k) + D(L" yeni") : std::wstring();
  };
  s.push_back({21, 11, D(L"Mesajlar") + yeni(0), false});
  s.push_back({22, 12, D(L"Mailler") + yeni(1), false});
  s.push_back({23, 13, D(L"Site ve isim"), false});
  if (takasAcikMasa)
    s.push_back({24, 10, D(L"Takas masası") + (takasSayi ? L"\t" + std::to_wstring(takasSayi.load()) + D(L" süren takas") : std::wstring()), false});
  s.push_back({8, 4, D(L"Ağın durumu") + (notlar ? L"\t" + std::to_wstring(notlar) + D(L" not") : std::wstring()), true});
  if (kasaYok()) s.push_back({6, 4, D(L"Cüzdan kur"), false});
  s.push_back({4, 4, D(L"Büyüt"), true});
  s.push_back({5, 4, D(L"Küçült"), false});
  s.push_back({3, 4, D(L"Duvar kâğıdına oturt"), false});
  s.push_back({7, ac(dalga), D(L"Dalgalanma"), false});
  s.push_back({2, ac(ustte), D(L"Hep üstte"), false});
  s.push_back({14, ac(haberAcik), D(L"Yeni mesaj ve maili bildir"), false});
  s.push_back({10, ac(acilisVar()), D(L"Windows açılınca başla"), false});
  s.push_back({13, 4, std::wstring(D(L"Dil")) + L"\t" + (ingilizce ? L"English" : L"Türkçe"), false});
  s.push_back({11, 4, D(L"Günlüğü aç"), true});
  if (GetFileAttributesW(dugumGunlugu().c_str()) != INVALID_FILE_ATTRIBUTES) s.push_back({12, 4, D(L"Düğümün günlüğünü aç"), false});
  s.push_back({9, 4, D(L"Kapat"), true});
  return s;
}
static void tepsiCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI"), hafif(L"Segoe UI Light");
  auto F = [&](float v) { return (float)pw(P, v); };
  Gdiplus::SolidBrush beyaz(Gdiplus::Color(255, 255, 255, 255)), soluk(Gdiplus::Color(205, 255, 255, 255));
  Gdiplus::Font fB(&hafif, F(30), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      f(&aile, (float)pyazi(P, 14), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  Gdiplus::StringFormat tek;
  tek.SetFormatFlags(Gdiplus::StringFormatFlagsNoWrap);
  tek.SetTrimming(Gdiplus::StringTrimmingEllipsisCharacter);
  std::wstring ad = demo ? D(L"Gösteri") : L"JJ", alt;
  {
    std::lock_guard<std::mutex> k(agListeKilit);
    for (const AgSecenek& a : agListe)
      if (a.kapi == agKapi) ad = agAdi(a);
  }
  if (demo) alt = D(L"Olaylar ve sayılar gerçek değil");
  else if (agVar) {
    std::wstring u;
    saglik(alt, u);
    alt = D(L"Blok ") + std::to_wstring(agBoy) + L"   \u00B7   " + alt;
  } else alt = agAciliyor ? D(L"Düğüm açılıyor") : D(L"Düğüm çalışmıyor");
  g.DrawString(ad.c_str(), -1, &fB, Gdiplus::RectF(F(26), F(20), P.g - F(46), F(44)), &tek, &beyaz);
  g.DrawString(alt.c_str(), -1, &f, Gdiplus::RectF(F(29), F(62), P.g - F(48), F(26)), &tek, &soluk);
  Gdiplus::Pen c(Gdiplus::Color(46, 255, 255, 255), 1.f);
  float y = 104;
  for (const TepsiSatir& s : tepsiSatirlari()) {
    if (s.ayrac) {
      g.DrawLine(&c, F(30), F(y + 6), P.g - F(30), F(y + 6));
      y += 13;
    }
    if (s.is != 5) y += 34;
  }
}
static void tepsiYenile() {
  if (!tepsiPencere) return;
  for (const TepsiSatir& s : tepsiSatirlari())
    if (HWND d = GetDlgItem(tepsiPencere, KT_BAS + s.is)) {
      SetWindowLongPtrW(d, GWLP_USERDATA, s.tur);
      SetWindowTextW(d, s.yazi.c_str());
      InvalidateRect(d, nullptr, FALSE);
    }
  panelCiz(tepsiPan);
}
static LRESULT CALLBACK tepsiIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  if (m == WM_NCHITTEST) return HTCLIENT; // stays in its place, cannot be moved
  LRESULT s;
  if (panelOrtak(tepsiPan, h, m, w, l, s)) return s;
  switch (m) {
  case WM_TIMER: {
    for (const TepsiSatir& r : tepsiSatirlari())
      if (HWND d = GetDlgItem(h, KT_BAS + r.is)) {
        wchar_t e[80] = L"";
        GetWindowTextW(d, e, 80);
        if (r.yazi != e) SetWindowTextW(d, r.yazi.c_str());
      }
    panelCiz(tepsiPan);
    return 0;
  }
  case WM_SETCURSOR: {
    HWND u = (HWND)w == h ? nullptr : (HWND)w;
    if (u != tepsiUzerinde) {
      HWND e = tepsiUzerinde;
      tepsiUzerinde = u;
      if (e) InvalidateRect(e, nullptr, FALSE);
      if (u) InvalidateRect(u, nullptr, FALSE);
    }
    break;
  }
  case WM_ACTIVATE:
    if (LOWORD(w) == WA_INACTIVE && !denemeKay) {
      tepsiKapandi = GetTickCount();
      PostMessageW(h, WM_CLOSE, 0, 0);
    }
    return 0;
  case WM_COMMAND: {
    const int is = LOWORD(w) - KT_BAS;
    if (LOWORD(w) == IDCANCEL) {
      DestroyWindow(h);
      return 0;
    }
    if (is <= 0 || is >= 100) return 0;
    POINT p{merkezX, merkezY};
    if (is == 2 || is == 3 || is == 4 || is == 5 || is == 7 || is == 10 || is == 14) {
      menuYap(is, p);
      tepsiYenile();
      return 0;
    } // a setting: the window stays open
    DestroyWindow(h);
    menuYap(is, p);
    if (is == 13) tepsiPenceresiAc(tepsiKose);
    return 0;
  }
  case WM_CLOSE: DestroyWindow(h); return 0;
  case WM_DESTROY:
    tepsiPencere = nullptr;
    tepsiUzerinde = nullptr;
    panelKapat(tepsiPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static void tepsiPenceresiAc(POINT f) {
  if (tepsiPencere || GetTickCount() - tepsiKapandi < 300) {
    if (tepsiPencere) DestroyWindow(tepsiPencere);
    return;
  } // a second click on the icon closes it
  const std::vector<TepsiSatir> sl = tepsiSatirlari();
  float yuk = 104 + 14;
  for (const TepsiSatir& s : sl) yuk += (s.is == 5 ? 0 : 34) + (s.ayrac ? 13 : 0);
  tepsiKose = f;
  if (!panelAc(tepsiPan, L"JJTepsi", korunan<tepsiIslem>, L"JJ", 380, yuk, 3, tepsiCizim, &f)) return;
  tepsiPencere = tepsiPan.p;
  SetWindowLongPtrW(tepsiPencere, GWL_EXSTYLE, (GetWindowLongPtrW(tepsiPencere, GWL_EXSTYLE) & ~WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW);
  float y = 104;
  HWND ilk = nullptr;
  for (const TepsiSatir& s : sl) {
    if (s.ayrac) y += 13;
    HWND d = panelDugme(tepsiPan, s.yazi.c_str(), KT_BAS + s.is, s.tur, s.is == 5 ? 190.f : 14.f, y, s.is == 4 || s.is == 5 ? 176.f : 352.f, 34);
    if (!ilk) ilk = d;
    if (s.is != 4) y += 34;
  } // larger and smaller stand side by side
  if (HWND d = GetDlgItem(tepsiPencere, KT_BAS + 13); d && pencereAcik()) EnableWindow(d, FALSE);
  panelCiz(tepsiPan);
  SetTimer(tepsiPencere, 1, 1000, nullptr);
  panelGoster(tepsiPan);
  if (!denemeKay) SetFocus(ilk);
}
// What must not be cut off without a question, besides a locked swap: a name that is being bought (1) and money that is on its way (2)
static int surenIs() { return (isimSuruyor ? 1 : 0) | (paraYolda ? 2 : 0); }
static int kapanIs = 0;       // the one that the window asks about
static bool kapanDevir = false, kapanGec = false; // the money is a name that is handed over; after the yes to the network kapanAg, otherwise the program closes
static AgSecenek kapanAg;
static int kapanEvet = 0; // those that were answered with yes; it counts until what was asked for is done or given up
static void kapat();
static void kapanCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI");
  Gdiplus::SolidBrush soluk(Gdiplus::Color(200, 255, 255, 255)), beyaz(Gdiplus::Color(255, 255, 255, 255));
  Gdiplus::StringFormat sf;
  auto F = [&](float v) { return (float)pw(P, v); };
  Gdiplus::Font f(&aile, F(17), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  if (kapanIs == 2) {
    panelBaslik(P, g, D(L"İŞ SÜRÜYOR"), kapanDevir ? D(L"Bir isim devrediliyor") : D(L"Bir ödeme gönderiliyor"));
    g.DrawString(D(L"İşlem başladı, sonucu daha gelmedi. Program şimdi kapanırsa ya da ağ değişirse işlem geri alınmış olmaz, sonucu da burada gösterilmez. Yeniden denemeden önce Hareketler'e bak."), -1,
                 &f, Gdiplus::RectF(F(56), F(146), F(608), F(130)), &sf, &soluk);
    return;
  }
  if (kapanIs) {
    panelBaslik(P, g, D(L"İŞ SÜRÜYOR"), D(L"Bir isim alınıyor"));
    g.DrawString(yerKoy(D(L"{1} daha alınmadı. Program şimdi kapanırsa ya da ağ değişirse iş yarım kalabilir: ayırdığın depozito kilitli kalır. Aynı cüzdanla ismi yeniden alırsan iş kaldığı yerden sürer; ağın verdiği süre içinde almazsan depozito yanar."),
                        kapanAd)
                     .c_str(),
                 -1, &f, Gdiplus::RectF(F(56), F(146), F(608), F(130)), &sf, &soluk);
    return;
  }
  panelBaslik(P, g, D(L"JJ KAPANIYOR"), D(L"Düğüm de dursun mu?"));
  g.DrawString(
      yerKoy(D(L"{1} için çalışan düğümü bu resim başlattı. Çalışmaya devam ederse zinciri izler, kazma açıksa kazar. Durursa resmi yeniden açtığında o da açılır."), kapanAd).c_str(),
      -1, &f, Gdiplus::RectF(F(56), F(146), F(608), F(80)), &sf, &soluk);
  if (!kapanDurum.empty()) g.DrawString(kapanDurum.c_str(), -1, &f, Gdiplus::RectF(F(56), F(226), F(608), F(52)), &sf, &beyaz);
}
static LRESULT CALLBACK kapanIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(kapanPan, h, m, w, l, s)) return s;
  switch (m) {
  case DM_GETDEFID: return MAKELONG(kapanIs ? KP_VAZGEC : KP_KALSIN, DC_HASDEFID);
  case WM_COMMAND:
    if (LOWORD(w) == KP_BIRAK) {
      const int evet = kapanEvet | kapanIs;
      const bool gec = kapanGec;
      const AgSecenek ag = kapanAg;
      DestroyWindow(h);
      kayit("suren is birakiliyor");
      kapanEvet = evet;
      if (gec) agGec(ag);
      else kapat();
      if (!kapanPencere) kapanEvet = 0;
    } else if ((LOWORD(w) == KP_KALSIN || LOWORD(w) == KP_DURSUN) && (surenIs() & ~kapanEvet)) { // it began while the question about the node stood here
      DestroyWindow(h);
      kapat();
    } else if (LOWORD(w) == KP_KALSIN) {
      DestroyWindow(h);
      if (ana) DestroyWindow(ana);
    } else if (LOWORD(w) == KP_DURSUN) {
      for (int i = KP_KALSIN; i <= KP_VAZGEC; i++) EnableWindow(GetDlgItem(h, i), FALSE);
      std::string c;
      DWORD kod = 0;
      arkada([&] {
        c = calistirIs(jjnetKomutu({L"stop", L"--data", kapanKlasor, L"--port", std::to_wstring(kapanKapi)}), "", kod);
      });
      if (!kod) {
        if (kapanPencere) DestroyWindow(kapanPencere);
        if (ana) DestroyWindow(ana);
      } else {
        kayit("kapanis: dugum durmadi: %s", kendiSozu(c).c_str());
        if (!kapanPencere) return 0;
        kapanDurum = D(L"Düğüm durdurulamadı, hâlâ çalışıyor. Yeniden dene ya da çalışır bırak.");
        for (int i = KP_KALSIN; i <= KP_VAZGEC; i++) EnableWindow(GetDlgItem(h, i), TRUE);
        panelCiz(kapanPan);
        InvalidateRect(h, nullptr, FALSE);
      }
    } else if (LOWORD(w) == KP_VAZGEC || LOWORD(w) == IDCANCEL) DestroyWindow(h);
    return 0;
  case WM_TIMER:
    if (kapanIs && !(surenIs() & kapanIs)) DestroyWindow(h); // it is done meanwhile: the question is no longer true
    return 0;
  case WM_CLOSE: DestroyWindow(h); return 0;
  case WM_DESTROY:
    kapanPencere = nullptr;
    kapanIs = kapanEvet = 0;
    panelKapat(kapanPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static bool kapanPenceresi() {
  if (kapanPencere) {
    SetForegroundWindow(kapanPencere);
    return true;
  }
  kapanDurum.clear();
  if (!panelAc(kapanPan, L"JJKapanis", korunan<kapanIslem>, D(L"JJ kapanıyor"), 720, 392, 0, kapanCizim)) return false;
  kapanPencere = kapanPan.p;
  HWND v = panelDugme(kapanPan, D(L"Çalışsın, resim kapansın"), KP_KALSIN, 1, 56, 290, 256, 52);
  panelDugme(kapanPan, D(L"Düğümü de durdur"), KP_DURSUN, 0, 328, 290, 190, 52);
  panelDugme(kapanPan, D(L"Vazgeç"), KP_VAZGEC, 0, 534, 290, 130, 52);
  panelCiz(kapanPan);
  panelGoster(kapanPan);
  if (!denemeKay) SetFocus(v);
  return true;
}
static bool kapanisIletisi(MSG& m) {
  const bool tus = m.message >= WM_KEYFIRST && m.message <= WM_KEYLAST, fare = m.message >= WM_MOUSEFIRST && m.message <= WM_MOUSELAST;
  if (!kapanPencere || (!tus && !fare) || (m.hwnd != kapanPencere && !IsChild(kapanPencere, m.hwnd))) return false;
  if (!pencereIletisi(kapanPencere, m)) {
    TranslateMessage(&m);
    DispatchMessageW(&m);
  }
  return true;
}
// Why Windows should not end now; nullptr: nothing runs that must not be cut off
static const wchar_t* kapanmaz() {
  if (takasYaz && (takasSuren() || (takasBekler && takasG == TG_ONAY && takasSart.adim != "take-offer"))) return D(L"Bir takas sürüyor. Bilgisayar kapanırsa takas ilerlemez, para kaybedilebilir.");
  const int is = surenIs();
  if (is & 1) return D(L"Bir isim alınıyor. Yarıda kalırsa depozito yanabilir.");
  return is ? D(L"Bir ödeme ya da isim devri gönderiliyor. Sonucu daha gelmedi.") : nullptr;
}
// While such work runs, closing and changing the network ask first. true: not now. ag: the network to go to, nothing: the program closes
static bool isDurdurur(const AgSecenek* ag) {
  const int kalan = surenIs() & ~kapanEvet;
  if (!kalan) return false;
  const int evet = kapanEvet;
  if (kapanPencere) DestroyWindow(kapanPencere);
  kapanEvet = evet;
  kapanIs = kalan & 1 ? 1 : 2;
  kapanDevir = paraYolda == 2;
  {
    std::lock_guard<std::mutex> k(isimKilit);
    kapanAd = isimYaz(isimAdi);
  }
  kapanGec = ag != nullptr;
  if (ag) kapanAg = *ag;
  if (!panelAc(kapanPan, L"JJKapanis", korunan<kapanIslem>, D(L"JJ: iş sürüyor"), 720, 392, 0, kapanCizim)) {
    kapanIs = kapanEvet = 0;
    return true;
  }
  kapanPencere = kapanPan.p;
  HWND v = panelDugme(kapanPan, D(L"Bitmesini bekle"), KP_VAZGEC, 1, 56, 290, 200, 52);
  panelDugme(kapanPan, ag ? D(L"Yine de ağı değiştir") : D(L"Yine de kapat"), KP_BIRAK, 0, 272, 290, 210, 52);
  panelCiz(kapanPan);
  panelGoster(kapanPan);
  if (!denemeKay) SetFocus(v);
  SetTimer(kapanPencere, 1, 500, nullptr);
  kayit("is suruyor (%d): once soruluyor", kapanIs);
  return true;
}
static void kapat() {
  if (isDurdurur(nullptr)) return;
  if (takasDurdurur()) return; // while a swap is locked its window asks first
  kapanKlasor.clear();
  const std::wstring benim = baslattigim();
  if (!benim.empty()) {
    std::lock_guard<std::mutex> k(agListeKilit);
    for (const AgSecenek& a : agListe)
      if (a.kapi == agKapi && a.acik && a.klasor == Ham(benim)) {
        kapanKlasor = benim;
        kapanKapi = a.kapi;
        kapanAd = agAdi(a);
      }
  }
  if (kapanKlasor.empty() || !agVar || !kapanPenceresi()) DestroyWindow(ana);
}
// ---------------------------------------------------------------- starting with Windows: off at first, switched on only in the menu (the user's own Run entry; the chosen network is read from the settings)
#ifdef JJ_DENETIM
static const wchar_t* ACILIS = L"Software\\JJDeneme\\Run"; // the check build does not touch the real entry
#else
static const wchar_t* ACILIS = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#endif
static std::wstring acilisKomut() {
  return Komut(resimKomutu()).satir();
}
static bool acilisVar() {
  wchar_t t[MAX_PATH + 8];
  DWORD n = sizeof t;
  return RegGetValueW(HKEY_CURRENT_USER, ACILIS, L"JJ", RRF_RT_REG_SZ, nullptr, t, &n) == ERROR_SUCCESS && acilisKomut() == t;
} // an entry for a copy somewhere else does not count as "on"
static void acilisYaz(bool ac) {
  const std::wstring k = acilisKomut();
  const LSTATUS s = ac ? RegSetKeyValueW(HKEY_CURRENT_USER, ACILIS, L"JJ", REG_SZ, k.c_str(), (DWORD)((k.size() + 1) * sizeof(wchar_t)))
                       : RegDeleteKeyValueW(HKEY_CURRENT_USER, ACILIS, L"JJ");
  kayit("acilista baslama: %s, sonuc %ld", ac ? D("acik") : D("kapali"), (long)s);
  if (s != ERROR_SUCCESS) bilgi(D(L"Windows bu ayarı kaydetmedi; değişiklik olmadı."));
}
