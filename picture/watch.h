// ---------------------------------------------------------------- a password that was typed does not wait for somebody else
// When the user leaves the computer (the session is locked, disconnected or switched, or the computer goes to sleep) every password field of the program is emptied: the room,
// the window of a site's request, the swap desk, the making of a wallet. After two minutes behind another program the room and the swap desk are emptied too.
// While a question stands open, or the wallet works, the password goes when that is over. The 24 words are no password and stay.
static const ULONGLONG PAROLA_GERIDE = 120000;
struct Bekci {
  ULONGLONG geride = 0; // since when another program is in front; 0: none is
  bool ayrildi = false; // the user has left the computer, and the password is still there
};
static Bekci odaBekci, masaBekci, kapiBekci, kasaBekci;
static const wchar_t* parolaNeden(const Bekci& b) {
  return b.ayrildi ? D(L"Bilgisayardan ayrıldın, parola silindi. Yeniden yaz.") : D(L"Pencere iki dakika arkada kaldı, parola silindi. Yeniden yaz.");
}
static bool pencereOnde(HWND h) {
  if (denemeKay) return !denemeArkada;
  const HWND on = GetForegroundWindow();
  return on && GetAncestor(on, GA_ROOTOWNER) == GetAncestor(h, GA_ROOTOWNER);
}
static bool dolu(HWND a) { return a && GetWindowTextLengthW(a); }
static bool masaDolu() { return std::any_of(std::begin(takasA), std::end(takasA), [](HWND a) { return dolu(a) && (GetWindowLongW(a, GWL_STYLE) & ES_PASSWORD); }); }
static void parolaBos() { // a password field has changed: what is typed after it was emptied was not there when the user left
  if (!dolu(ozParola)) odaBekci.ayrildi = false;
  if (!masaDolu()) masaBekci.ayrildi = false;
  if (!dolu(kapiParola)) kapiBekci.ayrildi = false;
  if (!dolu(kP1) && !dolu(kP2)) kasaBekci.ayrildi = false;
}
static bool kasaAyrildi() { return kasaBekci.ayrildi; }
static bool masaAyrildi() { return masaBekci.ayrildi; }
static void masaAyrildiKoy(bool ayrildi) { masaBekci.ayrildi = ayrildi && masaDolu(); } // the view was made again and the password from before put back
static bool bekciDoldu(Bekci& b, bool onde, ULONGLONG simdi, bool ayrildi) {
  if (onde) b.geride = 0;
  else if (!b.geride) b.geride = simdi;
  if (ayrildi) b.ayrildi = true;
  return (b.ayrildi || (!onde && simdi - b.geride >= PAROLA_GERIDE)) && !soruAcik() && !beklenen;
}
static bool alanBosalt(HWND a) {
  if (!a || !GetWindowTextLengthW(a)) return false;
  SetWindowTextW(a, L"");
  return true;
}
static void parolaBekci(ULONGLONG simdi, bool ayrildi) {
  if (!ozParola) odaBekci = Bekci{};
  else if (bekciDoldu(odaBekci, odaOnde(), simdi, ayrildi && dolu(ozParola)) && !odaIste_()) {
    const wchar_t* neden = parolaNeden(odaBekci); // before: an empty field forgets it (parolaBos)
    if (alanBosalt(ozParola)) {
      odaParolaSoz = neden;
      odaYenile();
    }
    odaBekci.ayrildi = false;
  }
  if (!takasPencere) masaBekci = Bekci{};
  else if (bekciDoldu(masaBekci, pencereOnde(takasPencere), simdi, ayrildi && masaDolu())) {
    const wchar_t* neden = parolaNeden(masaBekci);
    bool sildi = false;
    for (HWND a : takasA)
      if (a && (GetWindowLongW(a, GWL_STYLE) & ES_PASSWORD)) sildi |= alanBosalt(a);
    if (sildi) takasDe(takasParolaSoz = neden);
    masaBekci.ayrildi = false;
  }
  if (!kapiParola) kapiBekci = Bekci{};
  else if (bekciDoldu(kapiBekci, true, simdi, ayrildi && dolu(kapiParola))) {
    const wchar_t* neden = parolaNeden(kapiBekci);
    if (alanBosalt(kapiParola)) {
      kapiPan.durum = neden;
      panelCiz(kapiPan);
    }
    kapiBekci.ayrildi = false;
  }
  if (ayrildi && kasaPencere && kP1) kasaNokta(true); // at once, whatever the fields hold and whoever empties them
  if (!kasaPencere) kasaBekci = Bekci{};
  else if (bekciDoldu(kasaBekci, true, simdi, ayrildi && (dolu(kP1) || dolu(kP2)))) {
    const wchar_t* neden = parolaNeden(kasaBekci);
    const bool bir = alanBosalt(kP1), iki = alanBosalt(kP2);
    if (bir || iki) {
      kasaPan.durum = neden;
      panelCiz(kasaPan);
    }
    kasaBekci.ayrildi = false;
  }
  odaEksikBak(); // the end of a job in the background is no event of a field
}
static void ayrilisBak(UINT m, WPARAM w) { // what Windows says to the main window
  if (m == WM_WTSSESSION_CHANGE ? w == WTS_SESSION_LOCK || w == WTS_CONSOLE_DISCONNECT || w == WTS_REMOTE_DISCONNECT || w == WTS_SESSION_LOGOFF : w == PBT_APMSUSPEND) {
    gunluk("bekci: bilgisayardan ayrilindi (%u, %u)", m, (unsigned)w);
    parolaBekci(GetTickCount64(), true);
  }
}
static bool oturumDinlenir = false; // Windows says to the main window when the session is locked or left
static int denemeDinlenmez = 0; // check build: so many attempts fail
static bool oturumDinle(HWND h, const char* ad) {
  if (denemeDinlenmez > 0 && denemeDinlenmez--) return false;
  const HMODULE k = LoadLibraryExW(L"wtsapi32.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
  const auto f = k ? (BOOL(WINAPI*)(HWND, DWORD))GetProcAddress(k, ad) : nullptr;
  return f && f(h, 0 /* this session */);
}
static void oturumDinle(HWND h) { // asked again every two seconds until it is so: at the start of Windows its service may not be there yet. Said once, also to the user's log
  static bool soylendi = false;
  if (oturumDinlenir) return;
  oturumDinlenir = oturumDinle(h, "WTSRegisterSessionNotification");
  const DWORD hata = GetLastError();
  if (oturumDinlenir) gunluk("bekci: oturum dinleniyor");
  if (oturumDinlenir && soylendi) kayit(D("bilgisayarin kilitlenmesi artik dinleniyor"));
  if (!oturumDinlenir && !soylendi) kayit(D("bilgisayarin kilitlenmesi dinlenemiyor (hata %lu)"), hata);
  soylendi = true;
}
static bool bekciKur(HWND h) { // h: the main window, which is there as long as the program. Sleep is said to every window, the session only to one that has asked
  SetTimer(h, PAROLA_SAAT, 2000, nullptr);
  oturumDinle(h);
  return oturumDinlenir;
}
