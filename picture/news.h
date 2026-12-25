// ---------------------------------------------------------------- notices of Windows
// Every notice of the program goes through haberVer: a message or mail, work that has ended behind another program, the swap desk, the first start. Windows is given one at a time,
// the next when that one is over; so a click always belongs to the notice that is on the screen. None says who wrote, an amount or a name.
struct Haber {
  int oda = -1;  // the room that a click opens; -1: the window of the icon
  int kutu = 0;  // what it is about: HB_MESAJ, HB_MAIL, HB_SONUC; 0: it is not taken back
  std::wstring ust, yazi;
};
static std::vector<Haber> haberSira; // these wait
static Haber haberBu;                // Windows has this one
static bool haberVar = false, haberVerildi = false, haberGoruldu = false; // haberBu can still be clicked · it is not over yet · Windows has shown it
static ULONGLONG haberAn = 0, kutuDendi[2] = {0, 0}; // when it was given to Windows · when that a message (0) or a mail (1) has come was last said
static const ULONGLONG KUTU_ARA = 600000;            // the same is not said again before the box was read or this time has passed: anybody can write to an address
static NOTIFYICONDATAW haberSon{}; // what Windows was given last
static std::mutex haberKilit;
static std::vector<Haber> haberGelen; // from other threads
static bool denemeHaberOnde = false;  // check build: its rooms are never really in front
static void haberDoldur(NOTIFYICONDATAW& t, const std::wstring& ust, const std::wstring& y) {
  t = tepsi;
  t.uFlags = NIF_INFO;
  wcsncpy_s(t.szInfoTitle, ust.c_str(), _TRUNCATE);
  wcsncpy_s(t.szInfo, y.c_str(), _TRUNCATE); // empty: the notice is taken back
  t.dwInfoFlags = NIIF_USER;
}
static bool haberGonder(const std::wstring& ust, const std::wstring& y) {
  haberDoldur(haberSon, ust, y);
  if (!tepsiVar || denetim || denemeKay) return denetim || denemeKay; // check build: only what Windows would get
  const bool oldu = Shell_NotifyIconW(NIM_MODIFY, &haberSon) != 0;
  if (!oldu) kayit(D("bildirim verilemedi (hata %lu)"), GetLastError());
  return oldu;
}
static void haberIleri() { // the next one, if none is on the screen
  while (!haberVerildi && !haberSira.empty()) {
    haberBu = haberSira.front();
    haberSira.erase(haberSira.begin());
    haberAn = GetTickCount64();
    haberGoruldu = false;
    haberVar = haberVerildi = haberGonder(haberBu.ust, haberBu.yazi);
  }
}
static void haberBak(ULONGLONG simdi) { // Windows does not always say that a notice is over, and in its quiet time it does not show one: that must not hold up the others
  if (haberVerildi && simdi - haberAn >= (haberGoruldu ? 300000u : 20000u)) haberVerildi = false;
  haberIleri();
}
static void haberKoy(const Haber& h) {
  haberSira.push_back(h);
  haberIleri();
  static UINT_PTR saat = 0; // a timer of its own: nobody else has to know about it
  if (!saat) saat = SetTimer(nullptr, 0, 5000, [](HWND, UINT, UINT_PTR, DWORD) { haberBak(GetTickCount64()); });
}
static void haberVer(int oda, const wchar_t* ust, const std::wstring& y, int kutu) { // from any thread
  if (!tepsiVar && !denetim && !denemeKay) return;
  Haber h;
  h.oda = oda;
  h.kutu = kutu;
  h.ust = ust;
  h.yazi = y;
  if (GetCurrentThreadId() == anaIs) return haberKoy(h);
  std::lock_guard<std::mutex> k(haberKilit);
  haberGelen.push_back(h);
  PostMessageW(ana, WM_APP + 14, 0, 0);
}
static void haberGeldi() { // WM_APP + 14
  std::vector<Haber> l;
  {
    std::lock_guard<std::mutex> k(haberKilit);
    l.swap(haberGelen);
  }
  for (const Haber& h : l) haberKoy(h);
}
static void haberGeri(int kutu, int oda) { // it was read, or belongs to another wallet: its notice goes. oda: only a notice for this room; -1: any
  for (int n = 0; n < 2; n++)
    if (kutu & (1 << n)) kutuDendi[n] = 0;
  auto bitti = [&](Haber& h) {
    if (!(h.kutu & kutu) || (oda >= 0 && h.oda != oda)) return false;
    h.kutu &= ~kutu;
    if (h.kutu) h.oda = h.kutu & HB_MESAJ ? 1 : 2; // a message and a mail, one of them read: the click goes to the other
    return !h.kutu;
  };
  haberSira.erase(std::remove_if(haberSira.begin(), haberSira.end(), bitti), haberSira.end());
  if (haberVar && bitti(haberBu)) {
    haberVar = haberVerildi = false;
    haberGonder(L"", L"");
  }
  haberIleri();
}
static bool kutuOnde(int n) {
  if (!ozPencere || ozRenk != n + 1) return false;
  if (denemeKay) return denemeHaberOnde;
  const HWND on = GetForegroundWindow();
  return on && GetAncestor(on, GA_ROOTOWNER) == GetAncestor(ozPencere, GA_ROOTOWNER);
}
static void kutuHaber(int ne) { // thread of the windows (WM_APP + 12)
  const ULONGLONG simdi = GetTickCount64();
  for (int n = 0; n < 2; n++)
    if (!yeniKutu[n] || kutuOnde(n) || (kutuDendi[n] && simdi - kutuDendi[n] < KUTU_ARA)) ne &= ~(1 << n);
  if (!(ne & 3) || !haberAcik) return;
  for (int n = 0; n < 2; n++)
    if (ne & (1 << n)) kutuDendi[n] = simdi;
  gunluk("haber: %d", ne & 3);
  haberVer(ne & 1 ? 1 : 2, (ne & 3) == 3 ? D(L"JJ: yeni mesaj ve mail") : ne & 1 ? D(L"JJ: yeni mesaj") : D(L"JJ: yeni mail"), D(L"Açmak için tıkla."), ne & 3);
}
// A piece of work has ended and nobody looks at its room: that there is something to see, and where; not what it was, nor how it ended
static std::wstring isHaberYazi(int renk) { return yerKoy(D(L"Görmek için {1} odasını aç."), OZELLIK[renk].baslik); }
static void isHaberi(int renk) {
  if (odaAciliyor) { // a room is just being entered: it says it (WM_APP + 2)
    odaHaberBekler = true;
    return;
  }
  gunluk("is haberi: %d", renk);
  haberGeri(HB_SONUC, renk); // one for each room
  haberVer(renk, D(L"JJ: cüzdandan haber var"), isHaberYazi(renk), HB_SONUC);
}
static bool odaDolu() { // something would be lost if another room took its place
  if (!ozPencere || odaSonuyor) return false;
  if (beklenen > 0 || !IsWindowEnabled(ozPencere) || (odaGorulmedi && !odaDurumYazi.empty())) return true; // work, a question, a result nobody has seen
  for (HWND a : {ozAlan[0], ozAlan[1], ozAlan[2], ozParola})
    if (a && GetWindowTextLengthW(a)) return true;
  return false;
}
static void haberAc(const Haber& h) {
  const bool dolu = odaDolu(), burasi = ozPencere && !odaSonuyor && ozRenk == h.oda;
  if (burasi || dolu) { // what is written there stays
    if (!burasi) {
      odaBaskaSoz = yerKoy(D(L"Yeni bir şey var: {1} odası."), OZELLIK[h.oda].baslik);
      odaYenile();
    } else if (!dolu && (h.kutu & 3)) SetWindowTextW(ozHesap, L"0");
    if (!denemeKay) SetForegroundWindow(GetLastActivePopup(ozPencere)); // a question that stands open lies over the room
    return;
  }
  if (h.kutu & 3) { // the boxes of the first account are the ones that are counted
    if (ozHesap) SetWindowTextW(ozHesap, L"0");
    seciliHesap = 0;
  }
  if (!denemeKay) SetForegroundWindow(ana); // now, while the click counts: after the passage Windows may refuse it
  ozellikAc(h.oda);
  if (!denemeKay && sahne) SetForegroundWindow(sahne);
}
static bool haberTiklandi(UINT ne) { // true: a room was opened or brought to the front. A notice without a room opens the window of the icon
  if (ne == NIN_BALLOONSHOW) haberGoruldu = true;
  if ((ne == NIN_BALLOONTIMEOUT || ne == NIN_BALLOONHIDE) && haberGoruldu) { // one that was not shown yet is not over: this is said about the one before it
    haberVerildi = false;
    haberIleri();
  }
  if (ne != NIN_BALLOONUSERCLICK) return false;
  const Haber h = haberVar ? haberBu : Haber{};
  haberVar = haberVerildi = false;
  if (h.oda >= 0) haberAc(h);
  haberIleri();
  return h.oda >= 0;
}
