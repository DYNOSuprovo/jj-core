// JJ WALLET GATEWAY (page side). A site loads it with <script src="/.jj/cuzdan.js"></script>.
// The page never sees a key or a password: it leaves the request with the node, the wallet window on this computer asks the user, the wallet does the job, the result comes back here.
//   const me = await jj.istek({ is: 'kimlik' });                               -> { adres, jj, isim }
//   const box = await jj.istek({ is: 'mail-oku' });                            -> { adres, mailler: [{ kimden, kimdenAd, konu, metin, zaman, imzaTamam }] }
//   await jj.istek({ is: 'mail-gonder', kime, konu, metin });                  -> { tamam, alici }
//   await jj.istek({ is: 'ode', kime, miktar });                               -> { tamam, alici, aliciJj, miktar, ucret }   (miktar in JJ: 2.5 or "2,5"; the returned miktar is in base units, 1 JJ = 100000000)
//   const s = await jj.istek({ is: 'imzala', metin });                         -> { adres, jj, site, metin, imza }           (moves no money; the signature is bound to this site)
//   await jj.dogrula(s);                                                       -> true / false                              (whether the signature belongs to that address; for a signature made on another site, s.site must be set)
// Job names, field names and status values are part of the published contract and stay as they are.
// Throws if the user rejects or the job fails (message: "reddedildi", "zaman-asimi" or the reason the wallet gave).
window.jj = {
  istek: async function (is) {
    const c = await fetch('/.jj/cuzdan', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(is), cache: 'no-store' });
    const v = await c.json();
    if (!v.no) throw new Error(v.hata || 'kapi');
    for (;;) {
      await new Promise(function (resolve) { setTimeout(resolve, 600); });
      const s = await (await fetch('/.jj/cuzdan/' + v.no, { cache: 'no-store' })).json();
      if (s.durum === 'bekliyor') continue;
      if (s.durum === 'tamam') return s.sonuc;
      throw new Error(typeof s.neden === 'string' ? s.neden : (s.durum || 'kapi'));
    }
  },
  dogrula: async function (i) {
    const c = await fetch('/.jj/imza', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ adres: i.adres, metin: i.metin, imza: i.imza, site: i.site }), cache: 'no-store' });
    return (await c.json()).gecerli === true;
  },
};
