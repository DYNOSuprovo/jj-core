// ---------------------------------------------------------------- notices of Windows
// Every notice of the program goes through haberVer: a message or mail, work that has ended behind another program, the swap desk, the first start. Windows is given one at a time,
// the next when that one is over; and a click is taken for the one that was given last. Not tried on Windows yet: whether an older one that is still to be seen in its list can be clicked. None says who wrote, an amount or a name: whoever stands beside the computer reads it too. Only the one about an open swap says an hour.
struct Haber {
  int oda = -1;  // the room that a click opens; -1: the window of the icon
  int kutu = 0;  // what it is about: HB_MESAJ, HB_MAIL, HB_SONUC, HB_SORU, HB_TAKAS; 0: it is not taken back
  std::wstring ust, yazi;
};
static std::vector<Haber> haberSira; // these wait
static Haber haberBu;                // Windows has this one
static bool haberVar = false, haberVerildi = false, haberGoruldu = false; // haberBu can still be clicked · it is not over yet · Windows has shown it
static ULONGLONG haberAn = 0, kutuDendi[2] = {0, 0}; // when it was given to Windows · when that a message (0) or a mail (1) has come was last said
static int kutuBorc = 0;                             // 1 a message, 2 a mail came within that time: said when it has passed, if it is not read by then
static const ULONGLONG KUTU_ARA = 600000;            // the same is not said again before the box was read or this time has passed: anybody can write to an address
static NOTIFYICONDATAW haberSon{}; // what Windows was given last
static std::mutex haberKilit;
static std::vector<Haber> haberGelen; // from other threads
static bool denemeHaberOnde = false;                       // check build: its rooms are never really in front
static void haberDoldur(NOTIFYICONDATAW& t, const std::wstring& ust, const std::wstring& y) {
  t = tepsi;
  t.uFlags = NIF_INFO;
  wcsncpy_s(t.szInfoTitle, ust.c_str(), _TRUNCATE);
  wcsncpy_s(t.szInfo, y.c_str(), _TRUNCATE); // empty: the notice is taken back
  t.dwInfoFlags = NIIF_USER;
}
static bool haberGonder(const std::wstring& ust, const std::wstring& y) {
  haberDoldur(haberSon, ust, y);
  if (!tepsiVar) return false; // haberBak puts it there
  static bool once = true;
  const bool oldu = tepsiGonder(NIM_MODIFY, &haberSon);
  if (!oldu && once) kayit(D("bildirim verilemedi (hata %lu)"), GetLastError()); // tried again every five seconds, said once
  once = oldu;
  return oldu;
}
static void haberIleri() { // the next one, if none is on the screen
  if (haberVerildi || haberSira.empty() || !haberGonder(haberSira[0].ust, haberSira[0].yazi)) return; // not taken (the taskbar is gone): it waits for haberBak or tepsiKoy
  haberBu = haberSira[0];
  haberSira.erase(haberSira.begin());
  haberAn = GetTickCount64();
  haberGoruldu = false;
  haberVar = haberVerildi = true;
}
static bool takasMi(const Haber& h) { return h.kutu & (HB_SORU | HB_TAKAS); }
static void haberYeniden() { // the icon was put there again: what stood on the screen is gone with the old one. One of the swap desk is given again, for the desk says it only once
  if (haberVerildi && haberVar && takasMi(haberBu)) {
    haberSira.insert(haberSira.begin(), haberBu);
    haberVar = false;
  }
  haberVerildi = false;
  haberIleri();
}
static void haberBak(ULONGLONG simdi) { // Windows does not always say that a notice is over, and in its quiet time it does not show one: that must not hold up the others
  if (haberVerildi && simdi - haberAn >= (!haberGoruldu ? 20000u : !haberSira.empty() && takasMi(haberSira[0]) ? 30000u : 300000u)) haberVerildi = false;
  int ne = 0;
  for (int n = 0; n < 2; n++)
    if (kutuBorc & (1 << n) && simdi - kutuDendi[n] >= KUTU_ARA) ne |= 1 << n;
  if (ne) kutuHaber(ne);
  if (!tepsiVar && !haberSira.empty() && calisiyor) tepsiKoy();
  haberIleri();
}
static bool haberDuruyor(int kutu, int oda) { // one of these waits, or was given and can still be clicked
  auto bu = [&](const Haber& h) { return (h.kutu & kutu) && h.oda == oda; };
  return (haberVar && bu(haberBu)) || std::any_of(haberSira.begin(), haberSira.end(), bu);
}
static void haberKoy(const Haber& h) {
  auto ayni = [&](const Haber& o) { return o.kutu == h.kutu && o.oda == h.oda && o.ust == h.ust && o.yazi == h.yazi; };
  if (takasMi(h) && ((haberVerildi && haberVar && ayni(haberBu)) || std::any_of(haberSira.begin(), haberSira.end(), ayni))) return; // two swaps ask: one sentence, not the same one twice in a row
  haberSira.insert(takasMi(h) ? std::find_if_not(haberSira.begin(), haberSira.end(), takasMi) : haberSira.end(), h); // money that waits for its user comes before a message of a stranger
  haberIleri();
  static UINT_PTR saat = 0; // a timer of its own: nobody else has to know about it
  if (!saat) saat = SetTimer(nullptr, 0, 5000, [](HWND, UINT, UINT_PTR, DWORD) { haberBak(GetTickCount64()); });
}
static void haberVer(int oda, const wchar_t* ust, const std::wstring& y, int kutu) { // from any thread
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
// The texts: the title is JJ, and below it stands one short sentence that says what has happened. No second one, and nothing about what to do or to click
static const wchar_t* kutuYazi(int ne) { return ne == 3 ? D(L"Yeni mesaj ve mail var.") : ne == 1 ? D(L"Yeni mesaj var.") : D(L"Yeni mail var."); }
static void ilkAcilisHaberi() { // once, at the very first start. An icon that Windows does not take yet does not matter: the notice waits for it (haberBak)
  if (!ilkAcilis) return;
  ilkAcilis = false;
  ayarYaz(); // first: what cannot be written down would be said at every start
  if (GetFileAttributesW(ayarYolu().c_str()) == INVALID_FILE_ATTRIBUTES) return;
  gunluk("ilk haber");
  haberVer(-1, L"JJ", D(L"Ayarlar saatin yanındaki simgede."));
}
static void takasAc();
static bool haberGeri(int kutu, int oda) { // true: there was one. It was read, or belongs to another wallet: its notice goes. oda: only a notice for this room; -1: any
  for (int n = 0; n < 2; n++)
    if (kutu & (1 << n)) kutuDendi[n] = 0;
  kutuBorc &= ~kutu;
  bool vardi = false;
  auto bitti = [&](Haber& h) {
    if (!(h.kutu & kutu) || (oda >= 0 && h.oda != oda)) return false;
    vardi = true;
    h.kutu &= ~kutu;
    if (h.kutu & 3) { // a message and a mail, one of them read: the other is left
      h.oda = h.kutu;
      h.yazi = kutuYazi(h.kutu);
    }
    return !h.kutu;
  };
  haberSira.erase(std::remove_if(haberSira.begin(), haberSira.end(), bitti), haberSira.end());
  if (haberVar && bitti(haberBu)) {
    haberVar = haberVerildi = false;
    haberGonder(L"", L"");
  }
  if (kutu & (HB_SORU | HB_TAKAS)) { // and what another thread has just said
    std::lock_guard<std::mutex> k(haberKilit);
    haberGelen.erase(std::remove_if(haberGelen.begin(), haberGelen.end(), [&](const Haber& h) { return takasMi(h) && !(h.kutu & ~kutu); }), haberGelen.end());
  }
  haberIleri();
  return vardi;
}
static bool kutuOnde(int n) {
  if (!ozPencere || ozRenk != n + 1) return false;
  if (denemeKay) return denemeHaberOnde;
  const HWND on = GetForegroundWindow();
  return on && GetAncestor(on, GA_ROOTOWNER) == GetAncestor(ozPencere, GA_ROOTOWNER);
}
static void kutuHaber(int ne) { // thread of the windows (WM_APP + 12)
  const ULONGLONG simdi = GetTickCount64();
  if (!haberAcik) ne = 0;
  for (int n = 0; n < 2; n++) {
    const int bit = 1 << n;
    if (!(ne & bit)) continue;
    const bool erken = kutuDendi[n] && simdi - kutuDendi[n] < KUTU_ARA, soyle = yeniKutu[n] && !kutuOnde(n);
    kutuBorc = soyle && erken ? kutuBorc | bit : kutuBorc & ~bit;
    if (!soyle || erken || std::any_of(haberSira.begin(), haberSira.end(), [&](const Haber& h) { return h.kutu & bit; })) ne &= ~bit; // or one that says it still waits
  }
  if (!(ne & 3)) return;
  for (int n = 0; n < 2; n++)
    if (ne & (1 << n)) kutuDendi[n] = simdi;
  gunluk("haber: %d", ne & 3);
  haberVer(ne & 1 ? 1 : 2, L"JJ", kutuYazi(ne & 3), ne & 3);
}
// A piece of work has ended and nobody looks at its room: that there is something to see, and where; not what it was, nor how it ended
static std::wstring isHaberYazi(int renk) { return yerKoy(D(L"Cüzdandan haber var: {1} odası."), OZELLIK[renk].baslik); }
static void isHaberi(int renk) {
  if (odaAciliyor) { // a room is just being entered: it says it (WM_APP + 2)
    odaHaberBekler = true;
    return;
  }
  gunluk("is haberi: %d", renk);
  haberGeri(HB_SONUC, renk); // one for each room
  haberVer(renk, L"JJ", isHaberYazi(renk), HB_SONUC);
}
static bool odaYazili() { // a text or a password that is lost with the room
  for (HWND a : {ozAlan[0], ozAlan[1], ozAlan[2], ozParola})
    if (a && GetWindowTextLengthW(a)) return true;
  return false;
}
static bool odaDolu() { // something would be lost if another room took its place
  if (!ozPencere || odaSonuyor) return false;
  if (beklenen > 0 || !IsWindowEnabled(ozPencere) || (odaGorulmedi && !odaDurumYazi.empty())) return true; // work, a question, a result nobody has seen
  return odaYazili();
}
static HWND odaUstu() { // the window that takes the keys: the question that stands open over the room, or the room
  HWND on = ozPencere;
  if (!IsWindowEnabled(ozPencere))
    EnumThreadWindows(GetCurrentThreadId(), [](HWND h, LPARAM l) -> BOOL {
      if (GetWindow(h, GW_OWNER) != ozPencere || !IsWindowVisible(h) || !IsWindowEnabled(h)) return TRUE;
      *(HWND*)l = h;
      return FALSE;
    }, (LPARAM)&on);
  return on;
}
static void odaOne() {
  if (!denemeKay && IsWindowVisible(ozPencere)) SetForegroundWindow(odaUstu());
}
static void odaSec(int renk) { // a room was chosen from the icon or in the picture. The one that is open only comes forward; one with a text in it is left at the second choice
  if (ozPencere && !odaSonuyor && (ozRenk == renk || (odaYazili() && odaSecilen != renk))) {
    if (ozRenk != renk) {
      odaSecilen = renk;
      odaYenile();
    }
    return odaOne();
  }
  ozellikAc(renk);
}
static void haberAc(const Haber& h) {
  const bool burasi = ozPencere && !odaSonuyor && ozRenk == h.oda, baskaHesap = burasi && (h.kutu & 3) && hesapNo(); // the boxes of the first account are the ones that are counted
  if (odaDolu() || (burasi && !baskaHesap)) { // what is written there stays
    if (!burasi) odaBaska |= 1 << h.oda;
    else if ((h.kutu & 3) && !baskaHesap && !odaDolu()) odaKutuBasa();
    if ((h.kutu & 3) && hesapNo()) odaAnaKutu = true;
    if (!burasi || baskaHesap) odaYenile();
    return odaOne();
  }
  if (h.kutu & 3) {
    if (ozHesap) SetWindowTextW(ozHesap, L"0");
    seciliHesap = 0;
  }
  if (!denemeKay) SetForegroundWindow(ana); // now, while the click counts: after the passage Windows may refuse it
  ozellikAc(h.oda);
  if (!denemeKay && sahne) SetForegroundWindow(sahne);
}
static bool haberTiklandi(UINT ne) { // true: a room or the swap desk was opened or brought to the front. Any other notice opens the window of the icon
  if (ne == NIN_BALLOONSHOW) haberGoruldu = true;
  if ((ne == NIN_BALLOONTIMEOUT || ne == NIN_BALLOONHIDE) && haberGoruldu) { // one that was not shown yet is not over: this is said about the one before it
    haberVerildi = false;
    haberIleri();
  }
  if (ne != NIN_BALLOONUSERCLICK) return false;
  const Haber h = haberVar ? haberBu : Haber{};
  haberVar = haberVerildi = false;
  if (h.oda >= 0) haberAc(h);
  else if (takasMi(h)) {
    if (!denemeKay) SetForegroundWindow(ana); // while the click counts
    takasAc();
  }
  haberIleri();
  return h.oda >= 0 || takasMi(h);
}
