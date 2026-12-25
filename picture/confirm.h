// ---- confirm window: a site wants something from the wallet. The colour tells the kind: mail green, payment amber, identity and signature violet.
struct KapiYer {
  int kime = -1, konu = -1, metin = -1, metinYuk = 0, miktar = -1, notY = -1, parola = -1, durum = 0;
  int yer = 0; // which network, which account
  bool tasiyor = false, mail = false, konuUzun = false;
  float kay = 0; // the full address of a site without a name takes a line of its own
  std::wstring istek, notu, miktarYazi, yerYazi;
};
static Panel kapiPan;
// A window that somebody else can make appear must not find a click or a key that was meant for something else: its yes works a second after it has come up
enum { DUR_SAAT = 77, DUR_SURE = 1000 };
static void durDugme(HWND pencere, HWND dugme) {
  EnableWindow(dugme, FALSE);
  SetTimer(pencere, DUR_SAAT, DUR_SURE, nullptr);
}
// how high a text gets on a given width, in units of the panels
static float yaziBoyu(const std::wstring& y, const wchar_t* yazi, float boy, float en) {
  HDC dc = CreateCompatibleDC(nullptr);
  Gdiplus::RectF o;
  {
    Gdiplus::Graphics g(dc);
    g.SetTextRenderingHint(Gdiplus::TextRenderingHintAntiAliasGridFit);
    Gdiplus::FontFamily aile(yazi);
    Gdiplus::Font f(&aile, boy, Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
    g.MeasureString(y.c_str(), -1, &f, Gdiplus::RectF(0, 0, en, 4000), &o);
  }
  DeleteDC(dc);
  return o.Height;
}
static KapiYer kY;
static HWND kapiMetin = nullptr;
static bool kapiCalisiyor = false, kapiSoylendi = false; // the wallet program is at work for this request · the node has been given an answer
static bool kapiUzunAd(const std::wstring& a) { return a.size() > 28; } // does not fit in the large letters
static void kapiCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI"), hafif(L"Segoe UI Light"), sabitYazi(L"Consolas");
  Gdiplus::SolidBrush beyaz(Gdiplus::Color(255, 255, 255, 255)), soluk(Gdiplus::Color(168, 255, 255, 255)), acik(Gdiplus::Color(236, 255, 255, 255));
  Gdiplus::StringFormat sf, tek;
  tek.SetFormatFlags(Gdiplus::StringFormatFlagsNoWrap);
  tek.SetTrimming(Gdiplus::StringTrimmingEllipsisCharacter);
  auto F = [&](float v) { return (float)pw(P, v); };
  Gdiplus::Font fIstek(&aile, F(19), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fDeger(&hafif, F(23), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fNot(&aile, F(15), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fKucuk(&aile, F(13), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fMiktar(&hafif, F(38), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fAdres(&sabitYazi, F(16.5f), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  const std::wstring site = kapiSiteAdi(kapiAcik.site);
  panelBaslik(P, g, D(L"BİR SİTE İZİN İSTİYOR"), kapiUzunAd(site) ? D(L"Adresiyle açılan bir site") : site);
  if (kapiUzunAd(site)) g.DrawString(site.c_str(), -1, &fAdres, Gdiplus::RectF(F(54), F(142), F(640), F(26)), &tek, &beyaz); // in full
  g.DrawString(kY.istek.c_str(), -1, &fIstek, Gdiplus::RectF(F(56), F(146 + kY.kay), F(608), F(34)), &tek, &acik);
  g.DrawString(kY.yerYazi.c_str(), -1, &fNot, Gdiplus::RectF(F(56), F((float)kY.yer), F(608), F(42)), &sf, &acik);
  if (kY.kime >= 0) {
    panelEtiket(P, g, D(L"KİME"), (float)kY.kime);
    const std::wstring kime = genis(kapiAcik.kime);
    const bool uzun = kapiUzunAd(kime); // an address, never cut: small letters, on two lines if it has to be; for a mail the one below is the one that is used
    if (!uzun || !kY.mail) g.DrawString(kime.c_str(), -1, uzun ? &fAdres : &fDeger, Gdiplus::RectF(F(53), F(kY.kime + 18.f), F(uzun ? 632.f : 612.f), F(uzun ? 44.f : 36.f)), uzun ? &sf : &tek, &beyaz);
    if (kY.mail) g.DrawString(genis(kapiAcik.adres).c_str(), -1, &fAdres, Gdiplus::RectF(F(54), F(kY.kime + (uzun ? 24.f : 52.f)), F(640), F(26)), &tek, &beyaz);
  }
  if (kY.konu >= 0) {
    panelEtiket(P, g, D(L"KONU"), (float)kY.konu);
    g.DrawString(kY.konuUzun ? D(L"Uzun: tamamı aşağıda, metnin başında") : genis(kapiAcik.konu).c_str(), -1, &fDeger, Gdiplus::RectF(F(53), F(kY.konu + 18.f), F(612), F(36)), &tek, &beyaz);
  }
  if (kY.metin >= 0) {
    panelEtiket(P, g, kY.mail ? D(L"METİN") : D(L"İMZALANACAK YAZI"), (float)kY.metin);
    Gdiplus::GraphicsPath yol;
    yuvarlak(yol, Gdiplus::RectF(F(56), F(kY.metin + 26.f), F(608), F(kY.metinYuk + 20.f)), F(10));
    Gdiplus::Pen c(Gdiplus::Color(58, 255, 255, 255), 1.f);
    g.DrawPath(&c, &yol);
    if (kY.tasiyor) {
      Gdiplus::StringFormat saga;
      saga.SetAlignment(Gdiplus::StringAlignmentFar);
      g.DrawString(D(L"devamı var  \u00B7  tekerlekle kaydır"), -1, &fKucuk, Gdiplus::RectF(F(56), F(kY.metin + kY.metinYuk + 52.f), F(608), F(20)),
                   &saga, &soluk);
    }
  }
  if (kY.miktar >= 0) {
    panelEtiket(P, g, D(L"MİKTAR"), (float)kY.miktar);
    g.DrawString(kY.miktarYazi.c_str(), -1, &fMiktar, Gdiplus::PointF(F(51), F(kY.miktar + 14.f)), &beyaz);
    g.DrawString(D(L"Ayrıca küçük bir ağ ücreti ödenir."), -1, &fKucuk, Gdiplus::PointF(F(56), F(kY.miktar + 70.f)), &soluk);
  }
  if (kY.notY >= 0) g.DrawString(kY.notu.c_str(), -1, &fNot, Gdiplus::RectF(F(56), F((float)kY.notY), F(608), F(46)), &sf, &soluk);
  if (kY.parola >= 0) {
    panelEtiket(P, g, D(L"KASA PAROLAN  \u00B7  SİTE BUNU GÖRMEZ"), (float)kY.parola);
    panelAltCizgi(P, g, 56, 664, kY.parola + 58.f);
  }
  g.DrawString(P.durum.c_str(), -1, &fNot, Gdiplus::RectF(F(56), F((float)kY.durum - 4), F(608), F(64)), &sf, &acik);
}
static LRESULT CALLBACK kapiIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(kapiPan, h, m, w, l, s)) return s;
  switch (m) {
  case DM_GETDEFID: return 0; // no default button: Enter pressed for something else must not allow anything
  case WM_COMMAND: {
    int kim = LOWORD(w);
    if (kim == KP_PAROLA && HIWORD(w) == EN_CHANGE) parolaBos();
    if (kim == KP_RED || kim == IDCANCEL) {
      SendMessageW(h, WM_CLOSE, 0, 0);
    } else if (kim == KP_IZIN && IsWindowEnabled(kapiIzin) && !kapiCalisiyor) {
      std::string parola = kapiParola ? alanOku(kapiParola) : "";
      Silen parolaSil(parola);
      if (kapiParola && parola.empty()) {
        kapiPan.durum = D(L"Parolanı yaz.");
        panelCiz(kapiPan);
        SetFocus(kapiParola);
        return 0;
      }
      kapiPan.durum = D(L"Yapılıyor, birkaç saniye sürer…");
      EnableWindow(kapiIzin, FALSE);
      panelCiz(kapiPan);
      UpdateWindow(kapiIzin);
      HCURSOR imlec = SetCursor(LoadCursorW(nullptr, IDC_WAIT));
      std::string mesaj;
      bool yeniden = false, bitti = false;
      kapiCalisiyor = true;
      const KapiIstek bu = kapiAcik; // another request can stand in the window by the time this one is done
      if (!korumali("kapi", [&] { bitti = kapiYap(bu, parola, mesaj, yeniden); })) {
        mesaj = D("Beklenmeyen bir hata oldu. Para gittiyse Hareketler sekmesinde görünür.");
        korumali("kapi", [&] { kapiBirak(bu, "", KAPI_BILINMIYOR); });
      }
      kapiCalisiyor = false;
      kapiSoylendi = !yeniden; // the node has its answer: closing the window says nothing more
      if (!kapiPencere) return 0;
      SetCursor(imlec);
      if (bitti) DestroyWindow(h);
      else if (!yeniden) {
        kapiPan.durum = genis(mesaj);
        if (HWND r = GetDlgItem(h, KP_RED)) {
          SetWindowTextW(r, D(L"Kapat"));
          InvalidateRect(r, nullptr, FALSE);
        }
        SetWindowTextW(kapiParola, L"");
        EnableWindow(kapiParola, FALSE);
        panelCiz(kapiPan);
        InvalidateRect(kapiIzin, nullptr, FALSE);
      } else {
        kapiPan.durum = D(L"Parola yanlış. Yeniden dene.");
        SetWindowTextW(kapiParola, L"");
        EnableWindow(kapiIzin, TRUE);
        panelCiz(kapiPan);
        InvalidateRect(kapiIzin, nullptr, FALSE);
        SetFocus(kapiParola);
      }
    }
    return 0;
  }
  case WM_TIMER:
    if (w == DUR_SAAT) {
      KillTimer(h, DUR_SAAT);
      if (!kapiCalisiyor && !kapiSoylendi) EnableWindow(kapiIzin, TRUE);
      InvalidateRect(kapiIzin, nullptr, FALSE);
    }
    return 0;
  case WM_CLOSE: // not while the work runs: the site would hear "refused" although it may be done, and the next request would take this window's place
    if (kapiCalisiyor) return 0;
    if (!kapiSoylendi) {
      const KapiIstek k = kapiAcik;
      isci("kapi", [k] { kapiBirak(k, "", "reddedildi"); });
      gunluk("kapi: istek reddedildi (%s)", k.tur.c_str());
    }
    DestroyWindow(h);
    return 0;
  case WM_DESTROY:
    kapiPencere = nullptr;
    kapiParola = nullptr;
    kapiMetin = nullptr;
    kapiBekliyor = false;
    panelKapat(kapiPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
// the wallet that answers: its network and its account
static std::wstring kapiYerYazi(const KapiIstek& k) {
  return agYazi(k.yer) + L"\n" + hesapAdi(k.yer.hesap) + (k.hesapAdresi.empty() ? std::wstring() : L": " + adresKisa(k.hesapAdresi));
}
static void kapiPenceresiAc() {
  if (kapiPencere) return;
  {
    std::lock_guard<std::mutex> kl(kapiKilit);
    if (kapiSiradaki.no.empty()) return; // any program can send the message that opens this window: each request opens it once
    kapiAcik = kapiSiradaki;
    kapiSiradaki = KapiIstek{};
  }
  kapiSoylendi = false;
  const std::string& t = kapiAcik.tur;
  bool parolali = t != "kimlik", mail = t == "mail-gonder", odeme = t == "ode", imza = t == "imzala";
  int renk = (mail || t == "mail-oku") ? 2 : odeme ? 0 : 3;
  kY = KapiYer{};
  kY.mail = mail;
  kY.istek = t == "kimlik"     ? D(L"JJ adresini (ve varsa ismini) öğrenmek istiyor.")
             : t == "mail-oku" ? D(L"Gelen kutunu açıp maillerini okumak istiyor.")
             : odeme           ? D(L"Hesabından şu ödemeyi yapmak istiyor.")
             : imza            ? D(L"Şu yazıyı senin adına imzalamak istiyor.")
                               : D(L"Senin adına şu maili göndermek istiyor.");
  kY.kay = kapiUzunAd(kapiSiteAdi(kapiAcik.site)) ? 30.f : 0.f;
  int y = 186 + (int)kY.kay;
  kY.yer = y;
  kY.yerYazi = kapiYerYazi(kapiAcik);
  y += 58;
  kY.konuUzun = mail && yaziBoyu(genis(kapiAcik.konu), L"Segoe UI Light", 23, 590) > 36;
  if (mail) {
    kY.kime = y;
    y += kapiUzunAd(genis(kapiAcik.kime)) ? 66 : 94;
    kY.konu = y;
    y += 66;
    kY.metin = y;
    kY.metinYuk = 132;
    y += 26 + 132 + 20 + 34;
  }
  if (odeme) {
    kY.kime = y;
    y += 66;
    kY.miktar = y;
    y += 106;
    std::wstring mk = genis(kapiAcik.miktar);
    for (wchar_t& c : mk)
      if (c == L'.') c = ondalik();
    kY.miktarYazi = mk + L" JJ";
  }
  if (imza) {
    kY.metin = y;
    kY.metinYuk = 110;
    y += 26 + 110 + 20 + 30;
    kY.notY = y;
    kY.notu = D(L"Bu imza para göndermez; yalnız bu yazının senden geldiğini gösterir.");
    y += 42;
  }
  if (t == "kimlik") {
    kY.notY = y;
    kY.notu = D(L"Parola gerekmez. Bu izin yalnız adresini ve ismini verir; para çıkarmaz.");
    y += 50;
  }
  if (parolali) {
    kY.parola = y;
    y += 78;
  }
  kY.durum = y;
  y += 62;
  int dugmeY = y;
  y += 52 + 50;
  if (!panelAc(kapiPan, L"JJKapi", korunan<kapiIslem>, D(L"JJ cüzdanı: bir site izin istiyor"), 720, (float)y, renk, kapiCizim)) {
    kapiBekliyor = false;
    return;
  }
  kapiPencere = kapiPan.p;
  Panel& P = kapiPan;
  if (kY.metin >= 0) {
    std::wstring metin = satirlar(genisMetin(kapiAcik.metin));
    if (kY.konuUzun) metin = std::wstring(D(L"Konunun tamamı: ")) + genis(kapiAcik.konu) + L"\r\n\r\n" + metin; // the line above shows only its beginning
    kapiMetin = panelAlan(P, metin, ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL, 0, P.metin, 72, kY.metin + 36.f, 576, (float)kY.metinYuk);
    HDC dc = GetDC(kapiMetin);
    HGDIOBJ e = SelectObject(dc, P.metin);
    TEXTMETRICW tm{};
    GetTextMetricsW(dc, &tm);
    SelectObject(dc, e);
    ReleaseDC(kapiMetin, dc);
    kY.tasiyor = (int)SendMessageW(kapiMetin, EM_GETLINECOUNT, 0, 0) * tm.tmHeight > pw(P, (float)kY.metinYuk);
  }
  if (parolali) {
    kapiParola = panelAlan(P, L"", WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, KP_PAROLA, P.yazi, 50, kY.parola + 22.f, 614, 32);
    SendMessageW(kapiParola, EM_SETPASSWORDCHAR, 0x25CF, 0);
    SendMessageW(kapiParola, EM_LIMITTEXT, 200, 0);
  }
  kapiIzin = panelDugme(P, D(L"İzin ver"), KP_IZIN, 1, 56, (float)dugmeY, 190, 52);
  durDugme(kapiPencere, kapiIzin);
  panelDugme(P, D(L"Reddet"), KP_RED, 0, 264, (float)dugmeY, 120, 52);
  panelCiz(P);
  ShowWindow(kapiPencere, SW_SHOWNA); // a site must not take the keyboard away from what the user is doing: the window stands on top and blinks, but gets no key until it is clicked
  if (!denemeKay) FlashWindow(kapiPencere, TRUE);
  gunluk("kapi: bir site %s istiyor, soruluyor", kapiAcik.tur.c_str());
}
// ---- question about a high network fee. Waits and returns the answer. Enter, Esc and closing mean no; yes only with its own button.
// ucretTur (check build, --ucret-dene): "kabul" yes without a window · "enter", "esc", "kapat", "dugme" open the window outside the screen and answer that way. Without a window (check build) the answer is no.
enum { KU_VAZGEC = 401, KU_KABUL };
static Panel ucretPan;
static HWND ucretPencere = nullptr, ucretKabul = nullptr;
static bool ucretCevap = false;
static std::wstring ucretMiktar, ucretNe, ucretTur;
// a question ends: the room it has switched off is switched on before the window goes. Otherwise Windows brings some other program to the front, and that one would lie above the room
static HWND ucretKapali = nullptr, onayKapali = nullptr;
static void soruBitir(HWND h, HWND& kapali) {
  if (kapali && IsWindow(kapali)) EnableWindow(kapali, TRUE);
  kapali = nullptr;
  DestroyWindow(h);
}
static void ucretCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI"), hafif(L"Segoe UI Light");
  Gdiplus::SolidBrush beyaz(Gdiplus::Color(255, 255, 255, 255)), soluk(Gdiplus::Color(168, 255, 255, 255));
  Gdiplus::StringFormat sf, tek;
  auto F = [&](float v) { return (float)pw(P, v); };
  tek.SetFormatFlags(Gdiplus::StringFormatFlagsNoWrap);
  tek.SetTrimming(Gdiplus::StringTrimmingEllipsisCharacter);
  Gdiplus::Font fMetin(&aile, F(17), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fDeger(&hafif, F(23), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fNot(&aile, F(15), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fMiktar(&hafif, F(38), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  panelBaslik(P, g, D(L"ONAYIN GEREKİYOR"), D(L"Ağ ücreti yüksek"));
  g.DrawString(D(L"Düğüm bu iş için alışılandan yüksek bir ücret istiyor. Henüz hiçbir şey gönderilmedi."), -1, &fMetin,
               Gdiplus::RectF(F(56), F(144), F(608), F(52)), &sf, &soluk);
  const size_t sat = ucretNe.find(L'\n');
  const float k = sat == std::wstring::npos ? 0.f : 32.f; // if the work takes two lines (recipient below) the rest moves down
  panelEtiket(P, g, D(L"YAPILACAK İŞ"), 212);
  g.DrawString(ucretNe.substr(0, sat).c_str(), -1, &fDeger, Gdiplus::RectF(F(53), F(230), F(612), F(36)), &tek, &beyaz);
  if (k > 0) g.DrawString(ucretNe.substr(sat + 1).c_str(), -1, &fDeger, Gdiplus::RectF(F(53), F(262), F(612), F(36)), &tek, &beyaz);
  panelEtiket(P, g, D(L"İSTENEN AĞ ÜCRETİ"), 284 + k);
  g.DrawString((ucretMiktar + L" JJ").c_str(), -1, &fMiktar, Gdiplus::RectF(F(51), F(298 + k), F(614), F(54)), &tek, &beyaz);
  g.DrawString(D(L"Olağan ücret 0,001 JJ’dir. Kabul edersen bu ücret hesabından ayrıca çıkar ve geri gelmez. Vazgeçersen hiçbir şey gönderilmez."),
               -1, &fNot, Gdiplus::RectF(F(56), F(362 + k), F(608), F(48)), &sf, &soluk);
}
static LRESULT CALLBACK ucretIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(ucretPan, h, m, w, l, s)) return s;
  switch (m) {
  case DM_GETDEFID: return MAKELONG(KU_VAZGEC, DC_HASDEFID);
  case WM_COMMAND:
    if (LOWORD(w) == KU_KABUL) {
      if (!IsWindowEnabled(ucretKabul)) return 0;
      ucretCevap = true;
      soruBitir(h, ucretKapali);
    } else if (LOWORD(w) == KU_VAZGEC || LOWORD(w) == IDCANCEL) soruBitir(h, ucretKapali);
    return 0;
  case WM_TIMER:
    if (w == DUR_SAAT) {
      KillTimer(h, DUR_SAAT);
      EnableWindow(ucretKabul, TRUE);
      InvalidateRect(ucretKabul, nullptr, FALSE);
    }
    return 0;
  case WM_CLOSE: soruBitir(h, ucretKapali); return 0;
  case WM_DESTROY:
    ucretPencere = nullptr;
    ucretKabul = nullptr;
    panelKapat(ucretPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static bool ucretPenceresi(int renk, const std::wstring& ucret, const std::wstring& ne) {
  ucretCevap = false;
  ucretMiktar = ucret;
  for (wchar_t& c : ucretMiktar)
    if (c == L'.' || c == L',') c = ondalik();
  ucretNe = ne;
  const float ek = ne.find(L'\n') == std::wstring::npos ? 0.f : 32.f;
  if (!panelAc(ucretPan, L"JJUcret", korunan<ucretIslem>, D(L"JJ cüzdanı: ağ ücreti yüksek"), 720, 534 + ek, renk, ucretCizim)) return false;
  ucretPencere = ucretPan.p;
  HWND v = panelDugme(ucretPan, D(L"Vazgeç"), KU_VAZGEC, 1, 56, 432 + ek, 170, 52);
  ucretKabul = panelDugme(ucretPan, D(L"Ücreti kabul et"), KU_KABUL, 0, 244, 432 + ek, 190, 52);
  durDugme(ucretPencere, ucretKabul);
  panelCiz(ucretPan);
  panelGoster(ucretPan);
  if (!denemeKay) {
    FlashWindow(ucretPencere, TRUE);
    SetFocus(v);
  }
  return true;
}
static bool ucretSor(HWND sahip, int renk, const std::wstring& ucret, const std::wstring& ne) {
  if (ucretPencere) return false;
#ifdef JJ_DENETIM
  if (ucretTur == L"kabul") return true;
  if (!ana && ucretTur.empty()) return false;
#else
  if (!ana) return false;
#endif
  const bool kapat = sahip && IsWindowEnabled(sahip);
  if (kapat) EnableWindow(sahip, FALSE);
  ucretKapali = kapat ? sahip : nullptr;
  HCURSOR imlec = SetCursor(LoadCursorW(nullptr, IDC_ARROW));
  if (!ana) denemeKay = 30000;
  if (ucretPenceresi(renk, ucret, ne)) {
#ifdef JJ_DENETIM
    if (ucretTur == L"enter") PostMessageW(ucretPencere, WM_KEYDOWN, VK_RETURN, 0);
    else if (ucretTur == L"esc") PostMessageW(ucretPencere, WM_KEYDOWN, VK_ESCAPE, 0);
    else if (ucretTur == L"kapat") PostMessageW(ucretPencere, WM_CLOSE, 0, 0);
    else if (ucretTur == L"dugme")
      SetTimer(nullptr, 0, DUR_SURE + 300, [](HWND, UINT, UINT_PTR no, DWORD) {
        KillTimer(nullptr, no);
        if (ucretKabul) PostMessageW(ucretKabul, BM_CLICK, 0, 0);
      });
#endif
    MSG m;
    while (ucretPencere) {
      int r = GetMessageW(&m, nullptr, 0, 0);
      if (r <= 0) {
        if (ucretPencere) DestroyWindow(ucretPencere);
        ucretCevap = false;
        PostQuitMessage(0);
        break;
      }
      if (!pencereIletisi(ucretPencere, m)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
      }
    }
  }
  if (kapat && IsWindow(sahip)) {
    EnableWindow(sahip, TRUE);
    if (!denemeKay) SetForegroundWindow(sahip);
  }
  SetCursor(imlec);
  return ucretCevap;
}

// ---- last check: before any work that sends out JJ or a name. The terms are read from the node; "yes" is typing the amount (for a name, the name) again. Empty, wrong, Esc and closing mean no.
// onayTur (check build, --onay-dene): "dogru", "yanlis", "bos" open it outside the screen, type and press the button · "zorla" types something wrong and sends the request directly while the button is off · "vazgec", "alan": the right text, then the key Enter on "Vazgeç", or in the field
static long long miktarOku(const std::string& y) { // "12,5" -> 1250000000; not possible or not clear (1.000) -> -1
  size_t a = y.find_first_not_of(" \t"), b = y.find_last_not_of(" \t");
  if (a == std::string::npos) return -1;
  const std::string t = y.substr(a, b - a + 1);
  long long tam = 0, kus = 0;
  size_t i = 0, basla = 0;
  while (i < t.size() && isdigit((unsigned char)t[i])) {
    if (i >= 9) return -1;
    tam = tam * 10 + (t[i++] - '0');
  }
  if (!i) return -1;
  if (i < t.size()) {
    if (t[i] != ',' && t[i] != '.') return -1;
    const bool nokta = t[i] == '.' && !ingilizce;
    if (t[i] == ',' && ingilizce) return -1; // in English 1,000 is a thousand: a comma is refused, the point is the decimal mark
    basla = ++i;
    while (i < t.size() && isdigit((unsigned char)t[i])) {
      if (i - basla >= 8) return -1;
      kus = kus * 10 + (t[i++] - '0');
    }
    const size_t n = i - basla;
    if (!n || i < t.size() || (nokta && n == 3)) return -1;
    for (size_t k = n; k < 8; k++) kus *= 10;
  }
  const long long s = tam * 100000000 + kus;
  return s > 0 ? s : -1;
}
static std::string miktarYaz(long long b, char ayrac) {
  char t[48];
  snprintf(t, 48, "%lld%c%08lld", b / 100000000, ayrac, b % 100000000);
  std::string s = t;
  const size_t en = s.find(ayrac) + 3;
  while (s.size() > en && s.back() == '0') s.pop_back();
  return s;
} // no digit is rounded
static uint32_t bechTop(const std::vector<uint8_t>& d) {
  static const uint32_t G[5] = {0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3};
  uint32_t c = 1;
  for (uint8_t v : d) {
    const uint32_t b = c >> 25;
    c = ((c & 0x1ffffff) << 5) ^ v;
    for (int i = 0; i < 5; i++)
      if (b >> i & 1) c ^= G[i];
  }
  return c;
}
static bool jj1Dogru(const std::string& a) { // checksum of the jj1 address (bech32m): fails if one letter is wrong
  static const std::string H = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
  if (a.size() != 62 || a.compare(0, 4, "jj1q") != 0) return false;
  std::vector<uint8_t> d{3, 3, 0, 10, 10};
  for (size_t i = 3; i < a.size(); i++) {
    const size_t k = H.find(a[i]);
    if (k == std::string::npos) return false;
    d.push_back((uint8_t)k);
  }
  return bechTop(d) == 0x2bc830a3u;
}
static std::string kucukYaz(std::string t) {
  while (!t.empty() && isspace((unsigned char)t.back())) t.pop_back();
  size_t i = 0;
  while (i < t.size() && isspace((unsigned char)t[i])) i++;
  t.erase(0, i);
  for (char& c : t) c = (char)tolower((unsigned char)c);
  return t;
}
static std::string isimSade(const std::string& t) {
  std::string a = kucukYaz(t);
  if (a.size() > 3 && a.compare(a.size() - 3, 3, ".jj") == 0) a.resize(a.size() - 3);
  return a;
}
static bool isimMi(const std::string& a) {
  if (a.empty() || a.size() > 32) return false;
  for (char c : a)
    if (!((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-')) return false;
  return true;
}
static bool agKosul(int kapi, std::string& kural, long long& ucret, std::string& k) {
  const std::string d = kapiIstek(kapi, L"GET", L"/status", "");
  k = kapiIstek(kapi, L"GET", L"/rules", "");
  if (d.empty() || d[0] != '{' || k.empty() || k[0] != '{') return false;
  kural = jsonCoz(jsonAlan(d, 0, "rulesHash"));
  const std::string u = jsonAlan(k, 0, "minFee"), ad = jsonAlan(k, 0, "network");
  ucret = u.empty() ? 100000 : tamMi(u) ? jsonTam(u) : -1;
  if (jsonCoz(ad).empty() && asilZincirMi(kapi) != 1) return false; // a chain without a name: is it still the real one, asked now
  return !kural.empty() && ucret >= 0;
}
static std::wstring odemeSozu(const Onay& o) { // what a payment takes, and from which account
  std::wstring hesap = hesapSoz(o.yer.hesap);
  hesap = buyukHarf(hesap.substr(0, 1)) + hesap.substr(1); // it begins the sentence
  return D(L"Ağ ücreti ") + genis(miktarYaz(o.ucretBirim, ondalik())) + D(L" JJ. ") + hesap + D(L" cüzdanından toplam ") + genis(miktarYaz(o.birim + o.ucretBirim, ondalik())) + D(L" JJ çıkar.");
}
static bool onayHazirla(std::vector<std::string>& kalan, Onay& o, std::wstring& hata) {
  { // a wallet program that does not know --expect-network would pass over it: here it has to refuse a network that cannot be
    DWORD kod = 0;
    KasaYeri olmaz = o.yer;
    olmaz.ag = "?";
    olmaz.belli = true;
    if (cuzdanHam({"resolve"}, "", kod, olmaz).find("--expect-network") == std::string::npos) {
      hata = D(L"HATA: Bu programın yanındaki jjnet.exe eski; onaylı işlem için yenisi gerekiyor. Hiçbir şey gönderilmedi.");
      return false;
    }
  }
  std::string k;
  long long enAz = 0;
  if (!agKosul(o.yer.kapi, o.kural, enAz, k)) {
    hata = !k.empty() && k[0] == '{' && jsonCoz(jsonAlan(k, 0, "network")).empty() && !o.yer.belli ? D(L"HATA: Bu, adı olmayan özel bir ağ. Hangi ağ olduğu bilinmediği için burada cüzdan açılmaz.")
                                                                                                    : D(L"HATA: Düğüm cevap vermiyor. Hiçbir şey gönderilmedi.");
    return false;
  }
  // the wallet was chosen by the name read a while ago: the node has to be of that same network now, and again after the yes (onayGecerli)
  if (!(simdikiKasa() == o.yer) || !o.yer.belli || o.yer.yol.empty() || jsonCoz(jsonAlan(k, 0, "network")) != o.yer.ag) {
    hata = D(L"HATA: Düğümün hangi ağda olduğu kesinleşmedi. Hiçbir şey gönderilmedi; birazdan yeniden dene.");
    return false;
  }
  auto sifir = [&](const char* a) { return jsonTam(jsonAlan(k, 0, a)) == 0; };
  o.komut = kalan[0];
  const std::wstring hesap = hesapSoz(o.yer.hesap);
  auto resimce = [&](const std::string& yazilan) -> std::string { // found by the picture itself
    const std::string a = kucukYaz(yazilan);
    if (a.rfind("jj1", 0) == 0) {
      if (jj1Dogru(a)) return a;
      hata = D(L"HATA: Alıcı adresi yanlış: bir harfi eksik ya da hatalı. Hiçbir şey gönderilmedi.");
      return "";
    }
    const std::string i = isimSade(a);
    if (!isimMi(i)) {
      hata = D(L"HATA: Alıcı bir JJ ismi ya da jj1 ile başlayan bir adres olmalı. Hiçbir şey gönderilmedi.");
      return "";
    }
    const std::string c = kapiIstek(o.yer.kapi, L"GET", L"/name/" + yolu(ham(i)), ""), ad = c.empty() || c[0] != '{' ? "" : jsonCoz(jsonAlan(c, 0, "adres"));
    if (jj1Dogru(ad)) {
      o.isim = genis(i) + L".jj";
      return ad;
    }
    hata = L"HATA: " + genis(i) + D(L".jj diye kayıtlı bir isim yok. Hiçbir şey gönderilmedi.");
    return "";
  };
  auto alici = [&](const std::string& yazilan)
      -> std::
          string { // full jj1 address; empty: the error was written. The wallet program has to find the same address: what is shown is what the wallet will use
            const std::string a = resimce(yazilan);
            if (a.empty()) return "";
            DWORD kod = 0;
            const std::string c = cuzdanHam({"resolve", kucukYaz(yazilan)}, "", kod, o.yer), b = kucukYaz(c);
            if (kod && c.find("commands: ") != std::string::npos) {
              hata = D(L"HATA: Bu programın yanındaki jjnet.exe eski; onaylı gönderme için yenisi gerekiyor. Hiçbir şey gönderilmedi.");
              return "";
            }
            if (kod || !jj1Dogru(b)) {
              hata = D(L"HATA: Cüzdan programı alıcının adresini doğrulayamadı. Hiçbir şey gönderilmedi.");
              return "";
            }
            if (a != b) {
              hata = D(L"HATA: Alıcının adresi iki ayrı okumada farklı çıktı. Hiçbir şey gönderilmedi.");
              kayit("onay: alici adresleri farkli");
              return "";
            }
            return a;
          };
  if (o.komut == "send") {
    if (kalan.size() < 3) return false;
    o.birim = miktarOku(kalan[2]);
    if (o.birim <= 0) {
      hata = D(L"HATA: Miktar geçersiz. Örnek: 12,5 (binlik ayırmak için nokta kullanma).");
      return false;
    }
    const std::string a = alici(kalan[1]);
    if (a.empty()) return false;
    o.ucretBirim = sifir("feeHeight") ? 0 : enAz;
    kalan[1] = a;
    kalan[2] = miktarYaz(o.birim, '.');
    o.adres = genis(a);
    o.baslik = D(L"JJ gönderiyorsun");
    o.etiket = D(L"MİKTAR");
    o.buyuk = genis(miktarYaz(o.birim, ondalik())) + L" JJ";
    o.ucret = odemeSozu(o);
    o.uyari = D(L"Gönderilen JJ geri alınamaz. Adresi alıcının sana verdiğiyle karşılaştır.");
    o.sor = D(L"ONAY İÇİN MİKTARI BİR DAHA YAZ");
  } else {
    const std::string i = kalan.size() > 1 ? isimSade(kalan[1]) : "";
    if (!isimMi(i)) {
      hata = D(L"HATA: İsimde yalnız küçük harf, rakam ve tire olur; en çok 32 karakter.");
      return false;
    }
    o.beklenen = i;
    kalan[1] = i;
    o.etiket = D(L"İSİM");
    o.buyuk = genis(i) + L".jj";
    o.sor = D(L"ONAY İÇİN İSMİ BİR DAHA YAZ");
    const std::string c = kapiIstek(o.yer.kapi, L"GET", L"/name/" + yolu(ham(i)), "");
    if (c.empty() || c[0] != '{') {
      hata = D(L"HATA: Düğüm cevap vermiyor. Hiçbir şey gönderilmedi.");
      return false;
    }
    const bool bos = jsonAlan(c, 0, "bos") == "true";
    if (o.komut == "name-transfer") {
      if (bos) {
        hata = L"HATA: " + o.buyuk + D(L" diye kayıtlı bir isim yok.");
        return false;
      }
      if (sifir("transferHeight")) {
        hata = D(L"HATA: Bu ağda isim devri yok.");
        return false;
      }
      if (kalan.size() < 3) return false;
      const std::string a = alici(kalan[2]);
      if (a.empty()) return false;
      kalan[2] = a;
      o.adres = genis(a);
      o.ucretBirim = enAz;
      o.baslik = D(L"İsmini devrediyorsun");
      o.ucret = D(L"Ağ ücreti ") + genis(miktarYaz(enAz, ondalik())) + D(L" JJ, ") + hesap + D(L" cüzdanından çıkar.");
      o.uyari = D(L"Devir geri alınamaz. İsmin sitesi, maili ve mesaj adresi yeni sahibine geçer.");
    } else {
      static const long long BEDEL[5] = {500, 100, 20, 5, 1};
      const long long yerel = BEDEL[std::min<size_t>(i.size(), 5) - 1] * 100000000, soylenen = bos ? jsonTam(jsonAlan(c, 0, "fiyat")) : yerel;
      if (soylenen != yerel) {
        hata = D(L"HATA: Düğümün söylediği isim bedeli kurala uymuyor. Hiçbir şey gönderilmedi.");
        return false;
      }
      o.birim = yerel;
      o.ucretBirim = sifir("nameCommitHeight") ? 0 : enAz;
      o.baslik = bos ? D(L"İsim alıyorsun") : D(L"İsmi uzatıyorsun");
      o.ucret = D(L"İsmin bedeli ") + genis(miktarYaz(yerel, ondalik())) + D(L" JJ. Ağ ücreti en çok ") + genis(miktarYaz(o.ucretBirim, ondalik())) +
                D(L" JJ. İkisi de ") + hesap + D(L" cüzdanından çıkar.");
      o.uyari = bos ? D(L"İsmin bedeli yakılır, geri gelmez. İsim bir yıl senin olur.")
                    : D(L"Bu isim kayıtlı. Seninse bir yıl uzar ve bedeli yakılır; başkasınınsa hiçbir şey gönderilmez.");
    }
  }
  o.ag = agYazi(o.yer);
  return true;
}
static bool onayGecerli(const Onay& o) {
  std::string kural, k;
  long long u = 0;
  return simdikiKasa() == o.yer && agKosul(o.yer.kapi, kural, u, k) && kural == o.kural && (o.ucretBirim == 0 || u == o.ucretBirim) &&
         jsonCoz(jsonAlan(k, 0, "network")) == o.yer.ag;
}
enum { KO_VAZGEC = 501, KO_YAP, KO_ALAN };
static Panel onayPan;
static HWND onayPencere = nullptr, onayYap = nullptr, onayAlan = nullptr;
static bool onayCevap = false;
static Onay onayBu;
static std::wstring onayTur, onayPng, klasorDene;
static float onayKay() { return onayBu.adres.empty() ? 0.f : onayBu.isim.empty() ? 54.f : 84.f; } // if there is a recipient the rest moves down
static ULONGLONG onayAcildi = 0;
// the sentences about fee and danger are never cut: each box is as high as its text (measured a little narrower, the letters differ from screen to screen)
static float onayKutu(const std::wstring& y) { return std::max(46.f, yaziBoyu(y, L"Segoe UI", 16, 585) + 4); }
static float onayEk() { return onayKutu(onayBu.ucret) + onayKutu(onayBu.uyari) - 92; }
static bool soruAcik() { return onayPencere || ucretPencere; }
static bool onayTutuyor() {
  if (GetTickCount64() - onayAcildi < DUR_SURE) return false;
  const std::string y = onayAlan ? alanOku(onayAlan) : "";
  return onayBu.komut == "send" ? miktarOku(y) == onayBu.birim : !onayBu.beklenen.empty() && isimSade(y) == onayBu.beklenen;
}
static void onayCizim(Panel& P, Gdiplus::Graphics& g) {
  Gdiplus::FontFamily aile(L"Segoe UI"), hafif(L"Segoe UI Light"), sabitYazi(L"Consolas");
  Gdiplus::SolidBrush beyaz(Gdiplus::Color(255, 255, 255, 255)), soluk(Gdiplus::Color(224, 255, 255, 255));
  Gdiplus::StringFormat sf, tek;
  tek.SetFormatFlags(Gdiplus::StringFormatFlagsNoWrap);
  auto F = [&](float v) { return (float)pw(P, v); };
  Gdiplus::Font fBuyuk(&hafif, F(38), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fIsim(&hafif, F(23), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel), fMetin(&aile, F(16), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel),
      fAdres(&sabitYazi, F(16.5f), Gdiplus::FontStyleRegular, Gdiplus::UnitPixel);
  panelBaslik(P, g, D(L"SON KONTROL"), onayBu.baslik);
  panelEtiket(P, g, onayBu.etiket, 154);
  g.DrawString(onayBu.buyuk.c_str(), -1, &fBuyuk, Gdiplus::RectF(F(51), F(170), F(620), F(54)), &tek, &beyaz);
  float y = 236;
  if (!onayBu.adres.empty()) {
    panelEtiket(P, g, onayBu.komut == "send" ? D(L"ALICI") : D(L"YENİ SAHİBİ"), y);
    float a = y + 18;
    if (!onayBu.isim.empty()) {
      g.DrawString(onayBu.isim.c_str(), -1, &fIsim, Gdiplus::RectF(F(53), F(a), F(612), F(34)), &tek, &beyaz);
      a += 32;
    }
    g.DrawString(onayBu.adres.c_str(), -1, &fAdres, Gdiplus::RectF(F(54), F(a), F(640), F(26)), &tek, &beyaz);
  }
  y += onayKay();
  g.DrawString(onayBu.ucret.c_str(), -1, &fMetin, Gdiplus::RectF(F(54), F(y), F(612), F(onayKutu(onayBu.ucret))), &sf, &beyaz);
  y += onayKutu(onayBu.ucret) - 46;
  g.DrawString(onayBu.uyari.c_str(), -1, &fMetin, Gdiplus::RectF(F(54), F(y + 50), F(612), F(onayKutu(onayBu.uyari))), &sf, &soluk);
  y += onayKutu(onayBu.uyari) - 46;
  g.DrawString(onayBu.ag.c_str(), -1, &fMetin, Gdiplus::RectF(F(54), F(y + 98), F(612), F(24)), &sf, &soluk);
  panelEtiket(P, g, onayBu.sor, y + 142);
  panelAltCizgi(P, g, 56, 664, y + 196);
}
static LRESULT CALLBACK onayIslem(HWND h, UINT m, WPARAM w, LPARAM l) {
  LRESULT s;
  if (panelOrtak(onayPan, h, m, w, l, s)) return s;
  switch (m) {
  case DM_GETDEFID: return MAKELONG(KO_YAP, DC_HASDEFID);
  case WM_COMMAND:
    if (LOWORD(w) == KO_ALAN && HIWORD(w) == EN_CHANGE) {
      if (onayYap) {
        EnableWindow(onayYap, onayTutuyor());
        InvalidateRect(onayYap, nullptr, FALSE);
      }
    } else if (LOWORD(w) == KO_YAP) {
      if (onayTutuyor()) {
        onayCevap = true;
        soruBitir(h, onayKapali);
      }
    } else if (LOWORD(w) == KO_VAZGEC || LOWORD(w) == IDCANCEL) soruBitir(h, onayKapali);
    return 0;
  case WM_TIMER:
    if (w == DUR_SAAT && GetTickCount64() - onayAcildi >= DUR_SURE) {
      KillTimer(h, DUR_SAAT);
      EnableWindow(onayYap, onayTutuyor());
      InvalidateRect(onayYap, nullptr, FALSE);
    }
    return 0;
  case WM_CLOSE: soruBitir(h, onayKapali); return 0;
  case WM_DESTROY:
    onayPencere = onayYap = onayAlan = nullptr;
    panelKapat(onayPan);
    return 0;
  }
  return DefWindowProcW(h, m, w, l);
}
static bool onayPenceresi(int renk, const Onay& o) {
  onayCevap = false;
  onayBu = o;
  const float y = 236 + onayKay() + onayEk();
  onayAcildi = GetTickCount64();
  if (!panelAc(onayPan, L"JJOnay", korunan<onayIslem>, D(L"JJ cüzdanı: son kontrol"), 720, y + 322, renk, onayCizim)) return false;
  onayPencere = onayPan.p;
  onayAlan = panelAlan(onayPan, L"", WS_TABSTOP | ES_AUTOHSCROLL, KO_ALAN, onayPan.yazi, 54, y + 161, 610, 32);
  SendMessageW(onayAlan, EM_LIMITTEXT, 60, 0);
  onayYap = panelDugme(onayPan,
                       o.komut == "send"            ? D(L"Gönder")
                       : o.komut == "name-transfer" ? D(L"Devret")
                                                    : D(L"İsmi al"),
                       KO_YAP, 1, 56, y + 220, 170, 52);
  EnableWindow(onayYap, FALSE);
  SetTimer(onayPencere, DUR_SAAT, DUR_SURE + 20, nullptr);
  panelDugme(onayPan, D(L"Vazgeç"), KO_VAZGEC, 0, 244, y + 220, 130, 52);
  panelCiz(onayPan);
  panelGoster(onayPan);
  if (!denemeKay) SetFocus(onayAlan);
  return true;
}
static bool onaySor(HWND sahip, int renk, const Onay& o) {
#ifdef JJ_DENETIM
  if (onayPencere || (!ana && onayTur.empty())) return false;
#else
  if (onayPencere || !ana) return false;
#endif
  const bool kapat = sahip && IsWindowEnabled(sahip);
  if (kapat) EnableWindow(sahip, FALSE);
  onayKapali = kapat ? sahip : nullptr;
  if (!ana) denemeKay = 30000;
  if (onayPenceresi(renk, o)) {
#ifdef JJ_DENETIM
    if (!onayTur.empty()) {
      const std::wstring dogru = o.komut == "send" ? genis(miktarYaz(o.birim, ondalik())) : genis(o.beklenen);
      if (onayTur != L"bos") SetWindowTextW(onayAlan, (onayTur == L"dogru" || onayTur == L"vazgec" || onayTur == L"alan" ? dogru : dogru + L"1").c_str());
      if (!onayPng.empty()) panelGoruntu(onayPencere, onayPng);
      SetTimer(nullptr, 0, DUR_SURE + 300, [](HWND, UINT, UINT_PTR no, DWORD) {
        KillTimer(nullptr, no);
        if (!onayPencere) return;
        if (onayTur == L"vazgec" || onayTur == L"alan") {
          PostMessageW(onayTur == L"alan" ? onayAlan : GetDlgItem(onayPencere, KO_VAZGEC), WM_KEYDOWN, VK_RETURN, 0);
          return;
        }
        if (onayTur == L"zorla") PostMessageW(onayPencere, WM_COMMAND, KO_YAP, 0);
        else PostMessageW(onayYap, BM_CLICK, 0, 0);
        if (onayTur != L"dogru") PostMessageW(onayPencere, WM_CLOSE, 0, 0);
      });
    }
#endif
    MSG m;
    while (onayPencere) {
      int r = GetMessageW(&m, nullptr, 0, 0);
      if (r <= 0) {
        if (onayPencere) DestroyWindow(onayPencere);
        onayCevap = false;
        PostQuitMessage(0);
        break;
      }
      if (!pencereIletisi(onayPencere, m)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
      }
    }
  }
  if (kapat && IsWindow(sahip)) {
    EnableWindow(sahip, TRUE);
    if (!denemeKay) SetForegroundWindow(sahip);
  }
  kayit("onay: %s, %s", o.komut.c_str(), onayCevap ? D("evet") : D("hayir"));
  return onayCevap;
}
