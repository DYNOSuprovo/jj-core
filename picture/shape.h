// ---------------------------------------------------------------- random numbers: the same as Python's random.Random (MT19937)
struct Rastgele {
  uint32_t mt[624];
  int mti;
  explicit Rastgele(uint32_t tohum) {
    mt[0] = 19650218u;
    for (mti = 1; mti < 624; mti++) mt[mti] = 1812433253u * (mt[mti - 1] ^ (mt[mti - 1] >> 30)) + (uint32_t)mti;
    int i = 1;
    for (int k = 624; k; k--) {
      mt[i] = (mt[i] ^ ((mt[i - 1] ^ (mt[i - 1] >> 30)) * 1664525u)) + tohum;
      if (++i >= 624) {
        mt[0] = mt[623];
        i = 1;
      }
    }
    for (int k = 623; k; k--) {
      mt[i] = (mt[i] ^ ((mt[i - 1] ^ (mt[i - 1] >> 30)) * 1566083941u)) - (uint32_t)i;
      if (++i >= 624) {
        mt[0] = mt[623];
        i = 1;
      }
    }
    mt[0] = 0x80000000u;
    mti = 624;
  }
  uint32_t u32() {
    if (mti >= 624) {
      for (int k = 0; k < 624; k++) {
        uint32_t y = (mt[k] & 0x80000000u) | (mt[(k + 1) % 624] & 0x7fffffffu);
        mt[k] = mt[(k + 397) % 624] ^ (y >> 1) ^ ((y & 1u) ? 0x9908b0dfu : 0u);
      }
      mti = 0;
    }
    uint32_t y = mt[mti++];
    y ^= y >> 11;
    y ^= (y << 7) & 0x9d2c5680u;
    y ^= (y << 15) & 0xefc60000u;
    y ^= y >> 18;
    return y;
  }
  double sayi() {
    uint32_t a = u32() >> 5, b = u32() >> 6;
    return (a * 67108864.0 + b) / 9007199254740992.0;
  }
  double arasi(double a, double b) { return a + (b - a) * sayi(); }
};

// ---------------------------------------------------------------- the shape
static const double GW = 3840, GH = 2160, GX = GW / 2, GY = GH / 2;
static const float R4[4][3] = {
    {217, 119, 6}, {13, 148, 136}, {22, 163, 74}, {124, 58, 237}}; // amber mining · turquoise messages · green mail · violet sites and names
static const int BOLUSUM[4] = {10, 4, 2, 4};                       // block reward 5 JJ = 20 parts (the split in the rules)
static const float KENAR = 120;                                    // margin around the shape (units)
static const float JJGEN = 96, KOK = 0.83f;                        // width of the JJ (units) · the root branches start just outside the turning JJ

struct Dal {
  int ust, renk, derinlik;
  float kalin;
  std::vector<float> p;
};
struct Uc {
  float x, y;
  int renk, dal;
  float r;
};
struct Bag {
  int a, b;
  float alfa;
};
struct Yol {
  std::vector<float> n, boy;
  float toplam;
};
static std::vector<Dal> dallar;
static std::vector<Uc> uclar;
static std::vector<Bag> baglar;
static std::vector<Yol> yollar;
static std::vector<int> renkUclari[4], renkBaglari[4]; // renkBaglari: links with both ends in the same colour
static float enSol, enSag, enUst, enAlt, enUzak;

static void dalKur(Rastgele& g, double x, double y, double aci, double boy, double kalin, int renk, int derinlik, int ust) {
  if (derinlik <= 0 || boy < 14) {
    uclar.push_back({(float)x, (float)y, renk, ust, 0});
    return;
  }
  double px = x, py = y;
  std::vector<float> p{(float)x, (float)y};
  for (int i = 0; i < (int)(boy / 26); i++) {
    double a = aci + sin(i * 0.35 + derinlik) * 0.06;
    px += cos(a) * 26;
    py += sin(a) * 26;
    p.push_back((float)px);
    p.push_back((float)py);
  }
  int no = (int)dallar.size();
  dallar.push_back({ust, renk, derinlik, (float)kalin, std::move(p)});
  double ac = g.arasi(0.26, 0.46);
  for (int yon = -1; yon <= 1; yon += 2) {
    double sapma = g.arasi(-0.07, 0.07), oran = g.arasi(0.60, 0.76);
    dalKur(g, px, py, aci + yon * ac + sapma, boy * oran, kalin * 0.72, renk, derinlik - 1, no);
  }
}

static void sekilKur() {
  Rastgele g(9032026);
  for (int i = 0; i < 4; i++) {
    double taban = (45 + i * 90) * 3.14159265358979323846 / 180;
    for (int k = 0; k < 3; k++) dalKur(g, GX + cos(taban) * 70, GY + sin(taban) * 70, taban + (k - 1) * 0.30, 300, 7, i, 7, -1);
  }
  enSol = enUst = 1e9f;
  enSag = enAlt = -1e9f;
  enUzak = 0;
  for (size_t i = 0; i < uclar.size(); i++) {
    Uc& u = uclar[i];
    u.r = (float)g.arasi(2.5, 5.5);
    renkUclari[u.renk].push_back((int)i);
    enSol = std::min(enSol, u.x);
    enSag = std::max(enSag, u.x);
    enUst = std::min(enUst, u.y);
    enAlt = std::max(enAlt, u.y);
    enUzak = std::max(enUzak, (float)hypot(u.x - GX, u.y - GY));
  }
  // web: tips close to each other are linked
  const float ESIK = (float)(GW * 0.075);
  int gw = (int)(GW / ESIK) + 2, gh = (int)(GH / ESIK) + 2;
  std::vector<std::vector<int>> kare((size_t)gw * gh);
  auto hucre = [&](float v) { return std::clamp((int)floorf(v / ESIK), 0, std::max(gw, gh) - 1); };
  for (size_t i = 0; i < uclar.size(); i++)
    kare[(size_t)std::min(gh - 1, hucre(uclar[i].y)) * gw + std::min(gw - 1, hucre(uclar[i].x))].push_back((int)i);
  for (size_t i = 0; i < uclar.size(); i++) {
    int hx = std::min(gw - 1, hucre(uclar[i].x)), hy = std::min(gh - 1, hucre(uclar[i].y));
    for (int dy = -1; dy <= 1; dy++)
      for (int dx = -1; dx <= 1; dx++) {
        int x = hx + dx, y = hy + dy;
        if (x < 0 || y < 0 || x >= gw || y >= gh) continue;
        for (int j : kare[(size_t)y * gw + x]) {
          if (j <= (int)i) continue;
          float uz = (float)hypot(uclar[i].x - uclar[j].x, uclar[i].y - uclar[j].y);
          if (uz > ESIK) continue;
          float alfa = floorf(70 * powf(1 - uz / ESIK, 1.5f));
          if (alfa >= 5) {
            if (uclar[i].renk == uclar[j].renk) renkBaglari[uclar[i].renk].push_back((int)baglar.size());
            baglar.push_back({(int)i, j, alfa / 255});
          }
        }
      }
  }
  // the way from the core to each tip
  yollar.resize(uclar.size());
  for (size_t u = 0; u < uclar.size(); u++) {
    std::vector<int> zincir;
    for (int d = uclar[u].dal; d >= 0; d = dallar[d].ust) zincir.push_back(d);
    Yol& y = yollar[u];
    y.n = {(float)GX, (float)GY};
    for (size_t k = zincir.size(); k--;) y.n.insert(y.n.end(), dallar[zincir[k]].p.begin(), dallar[zincir[k]].p.end());
    y.n.push_back(uclar[u].x);
    y.n.push_back(uclar[u].y);
    y.boy = {0};
    for (size_t i = 2; i < y.n.size(); i += 2) y.boy.push_back(y.boy.back() + (float)hypot(y.n[i] - y.n[i - 2], y.n[i + 1] - y.n[i - 1]));
    y.toplam = y.boy.back();
  }
}
static void yolda(const Yol& y, float t, float& x, float& yy) { // t: 0 core .. 1 tip
  float hedef = std::clamp(t, 0.f, 1.f) * y.toplam;
  size_t a = 0, b = y.boy.size() - 1;
  while (b - a > 1) {
    size_t m = (a + b) / 2;
    if (y.boy[m] <= hedef) a = m;
    else b = m;
  }
  float k = (hedef - y.boy[a]) / std::max(1e-6f, y.boy[b] - y.boy[a]);
  x = y.n[a * 2] + (y.n[b * 2] - y.n[a * 2]) * k;
  yy = y.n[a * 2 + 1] + (y.n[b * 2 + 1] - y.n[a * 2 + 1]) * k;
}
