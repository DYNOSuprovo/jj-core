// ---------------------------------------------------------------- the moving part
enum { ODUL, GIRIS, CIKIS, KIVILCIM, SINYAL }; // SIGNAL: news of a job done in the web, on its way along the branch to the JJ
struct Parca {
  int tur, uc, cikis;
  float ax, ay, bx, by, renk[3], t, hiz, boyut, iz[14];
  int izN;
};
struct Bekleyen {
  double zaman;
  int uc;
  float renk[3], hiz, boyut;
};
static std::vector<Parca> parcalar;
static std::map<int, double> parlayan;
static std::vector<Bekleyen> isleniyor;
// REAL RECORDS: the tips show real things on the network. In amber each bright tip is an account that holds JJ, in violet a name;
// in turquoise and green as many tips shine as there are messages and mails on the network (who wrote to whom is not shown: the network does not know either).
// Which tip a record gets is computed from the digest of its name, always the same one. Empty tips stay dim. Read by kayitDongu / kayitOku.
struct CanliUc {
  int uc;
  std::wstring yazi;
};
struct KayitOlay {
  int a, b;
}; // KayitOlay: a real transaction; a the sender's tip, b the tip it arrives at (receiving account or bought name; -1 if none)
static std::atomic<int> agDugum{0}; // computers working on the network (this node + those it is linked to); 0 if the node cannot be reached
static std::mutex kayitKilit;
static std::vector<CanliUc> canliUc[4];
static std::vector<int> yeniParlayan;
static std::vector<KayitOlay> kayitOlaylar;
static std::atomic<int> yeniKutu[2]{}; // number of unread messages (0) and mails (1): written by kutuDongu, read by the picture and the windows
static int blok = 0, basilan = 0, islemSayisi = 0, mesajSayisi = 0, mailSayisi = 0, siteSayisi = 0;
static float atis = 0, donus = 0, yuk = 0; // yuk: transactions per second (smoothed); sets how fast the JJ turns
static const float YUK_SURE = 5;
static Rastgele olay(20261111);
static float rast(float a, float b) { return (float)olay.arasi(a, b); }
static int secUc() { return (int)(olay.sayi() * uclar.size()) % (int)uclar.size(); }
static const float PI = 3.14159265f;

static void odaKivilcim(int renk, int adet); // while a colour room is open the same event is seen on the branches of the room too
static void
blokCikti() { // block: the reward flows along the branches to the tips (amber mining, turquoise messages, green mail, violet sites and names)
  blok++;
  basilan += 5;
  atis = 1;
  for (int renk = 0; renk < 4; renk++)
    for (int k = 0; k < BOLUSUM[renk]; k++) {
      Parca p{};
      p.tur = ODUL;
      p.uc = renkUclari[renk][(size_t)(olay.sayi() * renkUclari[renk].size()) % renkUclari[renk].size()];
      memcpy(p.renk, R4[renk], sizeof p.renk);
      p.t = -rast(0.05f, 0.35f);
      p.hiz = rast(0.30f, 0.42f);
      p.boyut = 5;
      parcalar.push_back(p);
    }
  for (int renk = 0; renk < 4; renk++) odaKivilcim(renk, std::min(4, BOLUSUM[renk]));
}
static void islemGecti() { // transaction: from one tip into the JJ and out to another; each one makes the JJ turn a little faster
  islemSayisi++;
  Parca p{};
  p.tur = GIRIS;
  p.uc = secUc();
  p.cikis = secUc();
  p.renk[0] = 245;
  p.renk[1] = 239;
  p.renk[2] = 225;
  p.t = 1;
  p.hiz = rast(0.34f, 0.46f);
  p.boyut = 4.5f;
  parcalar.push_back(p);
}
static void kivilcim(int renk) { // the spark of a job, in the web of its own colour, from tip to tip
  if (renkBaglari[renk].empty()) return;
  if (renk != 0) odaKivilcim(renk, 1);
  const Bag& b = baglar[renkBaglari[renk][(size_t)(olay.sayi() * renkBaglari[renk].size()) % renkBaglari[renk].size()]];
  Parca p{};
  p.tur = KIVILCIM;
  p.ax = uclar[b.a].x;
  p.ay = uclar[b.a].y;
  p.bx = uclar[b.b].x;
  p.by = uclar[b.b].y;
  p.uc = b.b;
  p.cikis = renk != 0; // mining (amber) sends no news
  for (int m = 0; m < 3; m++) p.renk[m] = R4[renk][m] + (255 - R4[renk][m]) * 0.45f;
  p.hiz = rast(1.6f, 2.6f);
  p.boyut = 4;
  parcalar.push_back(p);
}
static void mesajGitti() {
  mesajSayisi++;
  kivilcim(1);
}
static void mailGitti() {
  mailSayisi++;
  kivilcim(2);
}
static void siteIstendi() {
  siteSayisi++;
  kivilcim(3);
}

// one frame: the still layer (shifted if it sways) is put on the surface, the moving part is drawn on top.
// What the movements mean:  spark in the web = a job of that colour was done (message carried, mail kept, page opened)
//                           light from the spark down to the JJ = the job was reported to the JJ (points)  ·  light from the JJ to the tips = block reward
//                           light from one tip into the JJ and out to another = a payment
static void kareCiz(double simdi, float dt, bool tam) {
  const bool dalgali = dalga && !dalgaPx.empty();
  const float kk = kalinlik(ol);
  if (dalgali) dalgaUygula(simdi);
  else memcpy(piksel, sabit.data(), (size_t)PW * PH * 4);
  kirli.clear();
  auto yer = [&](float x, float y, float& px, float& py) {
    px = X(x);
    py = Y(y);
    if (dalgali) kaydir(px, py);
  };
  {
    std::lock_guard<std::mutex> kl(kayitKilit); // tips of real records: a slowly breathing light; a new record shines
    for (int u : yeniParlayan) parlayan[u] = simdi + 2400;
    yeniParlayan.clear();
    for (int rk = 0; rk < 4; rk++) {
      float c[3] = {R4[rk][0] + (255 - R4[rk][0]) * 0.62f, R4[rk][1] + (255 - R4[rk][1]) * 0.62f, R4[rk][2] + (255 - R4[rk][2]) * 0.62f};
      for (const CanliUc& cu : canliUc[rk]) {
        const Uc& u = uclar[cu.uc];
        float px, py;
        yer(u.x, u.y, px, py);
        float nefes = 0.5f + 0.5f * sinf((float)(simdi / 1500.0) + cu.uc * 1.7f);
        isik(piksel, px, py, std::clamp(u.r * (1.5f + 0.5f * nefes) * kk, 2.4f, 5.5f * std::max(1.f, kk)), c, 0.50f + 0.30f * nefes, 1.2f);
      }
    }
  }

  for (auto it = parlayan.begin(); it != parlayan.end();) { // the tip it arrives at shines
    float k = (float)((it->second - simdi) / 900);
    if (k <= 0) {
      it = parlayan.erase(it);
      continue;
    }
    const Uc& u = uclar[it->first];
    float r = std::max(3.f, u.r * (2.5f + 6 * k) * kk), px, py;
    yer(u.x, u.y, px, py);
    isik(piksel, px, py, r, R4[u.renk], 0.75f * k, 1.4f);
    ++it;
  }
  for (size_t i = isleniyor.size(); i--;)
    if (isleniyor[i].zaman <= simdi) { // the transaction leaves the JJ
      Bekleyen b = isleniyor[i];
      isleniyor.erase(isleniyor.begin() + i);
      Parca p{};
      p.tur = CIKIS;
      p.uc = b.uc;
      memcpy(p.renk, b.renk, sizeof p.renk);
      p.hiz = b.hiz;
      p.boyut = b.boyut;
      parcalar.push_back(p);
    }
  for (int n = 0; n < 2; n++)
    if (yeniKutu[n] >
        0) { // unread message or mail: a bright dot at the outermost tip of that colour, a ring opening from it and a light going down to the JJ (no text)
      const int rk = n + 1;
      static int uc[2] = {-1, -1};
      if (uc[n] < 0 || uc[n] >= (int)uclar.size() || uclar[uc[n]].renk != rk) {
        float en = -1e9f;
        const float a = (rk + 0.5f) * PI / 2;
        for (int u : renkUclari[rk]) {
          const float d = uclar[u].x * cosf(a) + uclar[u].y * sinf(a);
          if (d > en) {
            en = d;
            uc[n] = u;
          }
        }
        if (uc[n] < 0) continue;
      }
      const Uc& u = uclar[uc[n]];
      float px, py;
      yer(u.x, u.y, px, py);
      const float devir = fmodf((float)(simdi / 2400.0) + n * 0.5f, 1.f), b = std::max(1.f, kk), halka = (7 + 26 * devir) * b,
                  c[3] = {R4[rk][0] + (255 - R4[rk][0]) * 0.55f, R4[rk][1] + (255 - R4[rk][1]) * 0.55f, R4[rk][2] + (255 - R4[rk][2]) * 0.55f},
                  ak[3] = {255, 255, 255};
      isik(piksel, px, py, 15 * b, c, 0.85f, 1.3f);
      isik(piksel, px, py, 6 * b, ak, 1.f, 0.6f);
      radyal(piksel, px, py, halka, true, [&](float t, float* k) {
        k[0] = c[0];
        k[1] = c[1];
        k[2] = c[2];
        k[3] = 0.9f * (1 - devir) * std::max(0.f, 1 - fabsf(t - 0.88f) / 0.12f);
      });
      static double son[2];
      if (simdi - son[n] > 4800) {
        son[n] = simdi;
        Parca h{};
        h.tur = SINYAL;
        h.uc = uc[n];
        memcpy(h.renk, c, sizeof h.renk);
        h.t = 1;
        h.hiz = 0.45f;
        h.boyut = 4.5f;
        parcalar.push_back(h);
      }
    }
  std::vector<Parca> yeni;
  for (size_t i = parcalar.size(); i--;) {
    Parca& p = parcalar[i];
    float x, y;
    bool bitti = false;
    if (p.tur == KIVILCIM) {
      p.t += dt * p.hiz;
      bitti = p.t >= 1;
      x = p.ax + (p.bx - p.ax) * p.t;
      y = p.ay + (p.by - p.ay) * p.t;
    } else if (p.tur == GIRIS || p.tur == SINYAL) {
      p.t -= dt * p.hiz;
      yolda(yollar[p.uc], p.t, x, y);
      if (p.t <= 0) {
        if (p.tur == GIRIS) {
          atis = std::max(atis, 0.45f);
          yuk += 1 / YUK_SURE;
          if (p.cikis >= 0) {
            Bekleyen b{simdi + 480, p.cikis, {p.renk[0], p.renk[1], p.renk[2]}, p.hiz, p.boyut};
            isleniyor.push_back(b);
          }
        } // if there is no tip to arrive at (probe, bond) the light ends at the JJ
        else
          atis = std::max(atis, 0.2f); // the news has reached the JJ
        parcalar.erase(parcalar.begin() + i);
        continue;
      }
    } else {
      p.t += dt * p.hiz;
      if (p.t < 0) continue;
      yolda(yollar[p.uc], p.t, x, y);
      bitti = p.t >= 1;
    }
    if (bitti) {
      if (p.tur != KIVILCIM) parlayan[p.uc] = simdi + 900;
      else if (p.cikis) {
        Parca h{};
        h.tur = SINYAL;
        h.uc = p.uc;
        memcpy(h.renk, p.renk, sizeof h.renk);
        h.t = 1;
        h.hiz = rast(0.55f, 0.8f);
        h.boyut = 3.4f;
        yeni.push_back(h);
        parlayan[p.uc] = simdi + 500;
      }
      parcalar.erase(parcalar.begin() + i);
      continue;
    }
    float px, py;
    yer(x, y, px, py);
    if (p.tur != KIVILCIM) { // a short trail behind it, getting thinner
      if (p.izN == 14) {
        memmove(p.iz, p.iz + 2, 12 * sizeof(float));
        p.izN = 12;
      }
      p.iz[p.izN++] = px;
      p.iz[p.izN++] = py;
      for (int k = 0; k + 2 < p.izN; k += 2) {
        float o = (k + 2) / (float)p.izN, r = std::max(1.2f, p.boyut * (0.5f + 0.9f * o) * kk);
        isik(piksel, p.iz[k], p.iz[k + 1], r, p.renk, 0.26f * o, 1);
      }
    }
    float r = std::max(3.5f, p.boyut * 2.8f * kk);
    radyal(piksel, px, py, r, true, [&](float t, float* c) {
      c[0] = p.renk[0];
      c[1] = p.renk[1];
      c[2] = p.renk[2];
      c[3] = t < 0.3f ? 0.95f - (0.53f / 0.3f) * t : 0.42f * (1 - t) / 0.7f;
    });
  }
  parcalar.insert(parcalar.end(), yeni.begin(), yeni.end());

  // only the JJ in the middle: its speed shows the number of transactions (none: slow, many: fast)
  atis = std::max(0.f, atis - dt * 1.5f);
  yuk *= expf(-dt / YUK_SURE);
  donus = fmodf(donus + (0.25f + 9 * (1 - expf(-yuk / 3))) * dt, 2 * PI);
  if (!logo.empty()) {
    float gen = JJGEN * (1 + 0.12f * atis * atis) * ol, yks = gen * logo[0].h / logo[0].w;
    logoCiz(ox, oy, gen, yks, donus, 1, nullptr, 0);
  }
  if (agDugum > 0) {
    int n = agDugum;
    float yr = JJGEN * 1.05f * ol,
          c[3] = {255, 250, 240}; // the computers on the network: dots circling slowly around the JJ; each is a working node (this computer included)
    for (int i = 0; i < n && i < 48; i++) {
      float a = donus * 0.3f + i * 2 * PI / n;
      isik(piksel, ox + cosf(a) * yr, oy + sinf(a) * yr, std::clamp(6.4f * ol, 2.6f, 5.f), c, 0.85f, 1.2f);
    }
  }
}
