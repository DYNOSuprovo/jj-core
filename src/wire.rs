//! Fixed protocol names.
//!
//! JJ started with Turkish identifiers, and some of them are part of data that is already signed, hashed or stored
//! on the running chain: transaction bodies (the signature covers the JSON text, field names included), the kinds of
//! transactions, texts signed by external wallets, key-derivation labels, the RandomX seed of the first epoch, and the
//! on-disk formats of the data directory and the keystore. Renaming any of them would invalidate existing data, so they
//! stay as they are. This module lists every one of them with its English meaning; the rest of the code base is English.
//! See PROTOCOL.md for the same tables in prose.

use serde_json::{Map, Value};
use std::path::Path;

/// Record kinds: transaction kinds (`tur` field, inside signed transaction bodies: para, isim, isim-niyet, devir, bag, deneme, denemeler, uye-ol, uye-cik, takas-kilit, takas-al) and
/// service record kinds (`t` field in hizmet.jsonl: site, kutu, bag, bag-sil, mail, and mail-gone: the identities of expired mail).
pub const TX_KINDS: &[(&str, &str)] = &[
    ("para", "transfer"),
    ("isim", "name registration"),
    ("isim-niyet", "name commitment (commit-reveal: hash of name, salt and sender, with a locked deposit)"),
    ("devir", "name transfer"),
    ("uye-ol", "become a finality member: lock the bond (from bondHeight on)"),
    ("uye-cik", "leave the finality members: start unbonding (from bondHeight on)"),
    ("takas-kilit", "lock coins for a swap: for a recipient, under a hash, until a height and a time (from swapHeight on)"),
    ("takas-al", "take the coins of a lock with the secret, or give them back without it (from swapHeight on)"),
    ("bag", "bind a node identity to a reward address"),
    ("bag-sil", "remove a bind"),
    ("kutu", "mailbox announcement"),
    ("site", "site announcement"),
    ("deneme", "probe result (written by a prober; below proberRecordHeight)"),
    ("denemeler", "probe results of one round (written by a prober; from proberRecordHeight on)"),
];

/// Finality v2 record kinds (`tur` field of the records in a block's `oylar` field; from `finalityV2Height` on).
pub const FINALITY_RECORD_KINDS: &[(&str, &str)] = &[
    ("oy", "finality vote record (one signed vote)"),
    ("kanit", "slashing evidence record (two signed votes of one member)"),
];

/// Work kinds a prober reports in a probe transaction (`is` field of a `deneme` transaction).
pub const PROBE_WORK_KINDS: &[(&str, &str)] = &[("site", "site"), ("mail", "mail"), ("mesaj", "message"), ("isim", "name lookup")];

/// Texts and labels that are signed, hashed or used for key derivation. Changing one changes existing signatures,
/// addresses or proof-of-work.
pub const SIGNED_TEXTS: &[(&str, &str)] = &[
    ("JJ site imzasi\nsite: {}\n{}", "site manifest signature text"),
    ("JJ baglama\nisim: {}\nadres: {}\nzaman: {}", "name-bridge binding text, signed by an external wallet (Ethereum, Solana)"),
    ("JJ ag {}", "root hash input of a named network"),
    ("kilit|{}", "finality vote text, signed by a finality member"),
    ("kilit2|{}|{}|{}|{}|{}", "finality v2 vote text (chain root, target height, target hash, source height, source hash), signed by a member"),
    ("JJ dugum listesi|{}", "digest input of a prober's node list (the addresses in the order of their numbers), in its records"),
    ("JJ RandomX tohum 0", "RandomX key of the first epoch"),
    ("jj posta kutusu", "HMAC label that derives a mailbox key from the seed"),
    ("jj-zarf", "HKDF label of the envelope key"),
    ("jj-mail|{}", "mail tag input"),
    ("jj mailbox epoch", "HMAC label that derives an epoch mailbox key from the seed (input: <account>|<epoch>)"),
    ("jj-mail-day|{}|{}", "daily mail tag input of an epoch mailbox (mailbox key, UNIX day)"),
    ("jj-mesaj|{}|{}", "message tag input"),
    ("JJ noise static\n{}\n{}", "node-to-node transport: the node identity signs (network root, Noise static public key hex)"),
    ("jj takas sirri", "HMAC label of the key that the secrets of swaps are made with, from the seed"),
    ("jj-takas-istek|{}", "request for a swap, signed by the buyer of the JJ (sha256 of its JSON)"),
    ("jj-takas-soz|{}", "answer to it after the JJ are locked, signed by the seller (sha256 of its JSON)"),
    ("jj-teklif|{}", "offer to sell or buy JJ against another coin, signed by its maker (sha256 of its JSON)"),
    ("jj-teklif-al|{}", "word about an offer that somebody takes, signed by the taker or the maker (sha256 of its JSON)"),
    ("jj-teklif-ret|{}", "a take that the maker of the offer declines, signed by the maker (sha256 of the take's first word)"),
    ("jj-takas-odeyen|{}", "the address of the other chain that a swap is paid from, signed with that address's key (sha256 of the request's JSON)"),
    ("jj-noise/1|{}", "node-to-node transport: Noise prologue (network root); also the HTTP Upgrade token jj-noise/1"),
];

/// Work-stamp inputs (anti-spam proof of work over these texts; nodes recompute them).
pub const STAMP_TEXTS: &[(&str, &str)] = &[("kutu|{}", "mailbox announcement stamp"), ("mail2|{}|{}", "mail stamp"), ("zarf2|{}|{}", "envelope stamp"), ("teklif|{}", "stamp of an offer"), ("teklif-al|{}", "stamp of a word about an offer")];

/// Wallet-gateway job names. Sites already published on the network call `jj.istek({ is: <job> })` with these words.
pub const GATEWAY_JOBS: &[(&str, &str)] = &[("kimlik", "identity"), ("mail-oku", "read mail"), ("mail-gonder", "send mail"), ("ode", "pay"), ("imzala", "sign")];

/// JSON field names of the data formats: transaction and block bodies, the chain and service files in the data directory,
/// the keystore, node-to-node messages and the HTTP API. They are kept as they are, so that existing data, existing
/// peers and already published pages keep working. Meanings:
pub const DATA_FIELDS: &[(&str, &str)] = &[
    ("ad", "name"),
    ("bos", "free"),
    ("fiyat", "price"),
    ("adres", "address"),
    ("adresKutu", "address's mailbox"),
    ("adresler", "addresses"),
    ("agSaati", "network clock"),
    ("al", "to (recipient)"),
    ("alici", "recipient"),
    ("aliciJj", "recipient's JJ address"),
    ("anahtar", "key"),
    ("arz", "supply"),
    ("askida", "suspended"),
    ("bag", "bind (node identity to reward address)"),
    ("bagSayisi", "bind count"),
    ("bakiye", "balance"),
    ("basari", "success"),
    ("basilan", "minted"),
    ("bekle", "wait (supervisor job)"),
    ("bekleyen", "pending"),
    ("bekleyenIslem", "pending tx count"),
    ("bekliyor", "waiting"),
    ("beyan", "manifest"),
    ("bicim", "format"),
    ("bilinenEs", "known peer count"),
    ("birim", "unit"),
    ("bitis", "expiry"),
    ("blok", "block"),
    ("blokAraligi", "block interval"),
    ("boy", "size / height"),
    ("bozuk", "broken"),
    ("damga", "work stamp"),
    ("deneme", "probe"),
    ("denetlenmedi", "unchecked"),
    ("denemeIslemi", "probe tx count"),
    ("depozito", "deposit (locked by a name commitment)"),
    ("ekSureSonu", "last height of a name's grace period"),
    ("disIsim", "external name"),
    ("dolgu", "padding"),
    ("dosya", "file"),
    ("dosyalar", "files"),
    ("dugum", "node"),
    ("duranMail", "stored mail count"),
    ("duranMesaj", "stored message count"),
    ("durum", "state / status"),
    ("eksik", "missing"),
    ("esSayisi", "peer count"),
    ("etiket", "tag"),
    ("fark", "difference"),
    ("gecerli", "valid"),
    ("gecici", "temporary"),
    ("gelen", "incoming"),
    ("gercekIslem", "real tx count"),
    ("gerekenIs", "required work"),
    ("giden", "outgoing"),
    ("gizli", "secret"),
    ("gon", "from (sender)"),
    ("govde", "body"),
    ("gun", "day"),
    ("gunler", "days"),
    ("hata", "error"),
    ("hepsi", "all"),
    ("hesap", "account"),
    ("ic", "inner"),
    ("icerik", "content"),
    ("imza", "signature"),
    ("imza1", "signature of the first vote of a kanit record"),
    ("imza2", "signature of the second vote of a kanit record"),
    ("imzalar", "signatures"),
    ("imzalayan", "signer"),
    ("imzaTamam", "signature valid"),
    ("is", "work"),
    ("isim", "name"),
    ("isimler", "names"),
    ("isimSayisi", "name count"),
    ("islem", "tx"),
    ("islemTurleri", "tx kinds"),
    ("isler", "jobs"),
    ("istek", "request"),
    ("iv", "iv"),
    ("jj", "JJ address"),
    ("kabul", "accepted"),
    ("kalan", "remaining"),
    ("kapi", "gateway port"),
    ("kasa", "keystore"),
    ("kayit", "log / record"),
    ("kaynak", "source"),
    ("kazan", "miner"),
    ("kazanAdres", "miner address"),
    ("kazanAdresSon1000", "miner addresses of the last 1000 blocks"),
    ("kazdigi", "mined count"),
    ("kazmaGucu", "mining power"),
    ("kdf", "key derivation"),
    ("kelimeGecerli", "mnemonic valid"),
    ("kelimeler", "mnemonic"),
    ("kesin", "confirmed"),
    ("kesinOdul", "confirmed reward"),
    ("kilit", "finality"),
    ("kilitEnAz", "finality minimum"),
    ("kilitUyesi", "finality member"),
    ("kilitYuksekligi", "finalized height"),
    ("kimden", "from"),
    ("kimdenAd", "sender name"),
    ("kimdenJj", "sender JJ address"),
    ("kime", "to"),
    ("kimlik", "identity"),
    ("komut", "command"),
    ("konu", "subject"),
    ("kopru", "bridge"),
    ("kova", "bucket"),
    ("kural", "rules"),
    ("kutu", "mailbox"),
    ("id", "node-to-node transport binding: the node identity address"),
    ("sig", "node-to-node transport binding: the identity's signature over the Noise static key"),
    ("caps", "capabilities a mailbox manifest announces: \"epoch1\" epoch keys and daily mail tags, \"pad1\" padding format 1 (optional)"),
    ("mailEtiketi", "mail tag"),
    ("maili", "the mail"),
    ("mailler", "mails"),
    ("mailSayisi", "mail count"),
    ("mesaj", "message"),
    ("mesajEtiketi", "message tag"),
    ("mesaji", "the message"),
    ("metin", "text"),
    ("miktar", "amount"),
    ("nabiz", "heartbeat URL"),
    ("neden", "reason"),
    ("nonce", "nonce"),
    ("odeme", "payouts"),
    ("odul", "reward"),
    ("odulAdres", "reward address"),
    ("onceki", "previous block"),
    ("ozet", "hash"),
    ("ozetler", "hashes"),
    ("para", "transfer"),
    ("parola", "password"),
    ("postaKutusu", "mailbox"),
    ("puan", "score"),
    ("red", "rejected"),
    ("ret", "rejected"),
    ("saat", "clock"),
    ("saatFarki", "clock difference"),
    ("sahip", "owner"),
    ("sec", "selection"),
    ("sifre", "ciphertext"),
    ("sinir", "limit"),
    ("sira", "sequence number"),
    ("siteIstek", "site request"),
    ("siteSayisi", "site count"),
    ("sonBloklar", "last blocks"),
    ("sonIsim", "last name"),
    ("sonuc", "result"),
    ("sonZaman", "last block time"),
    ("surum", "version"),
    ("t", "time"),
    ("tamam", "ok"),
    ("tepe", "tip"),
    ("tohum", "seed"),
    ("toplamIs", "total work"),
    ("toplamUcret", "total fees"),
    ("trafik", "traffic"),
    ("tur", "kind"),
    ("oy", "vote text of an oy record"),
    ("oy1", "first vote text of a kanit record"),
    ("oy2", "second vote text of a kanit record"),
    ("oylar", "finality records of a block (oy and kanit), from finalityV2Height on; hashed as v"),
    ("tuz", "salt"),
    ("txler", "transactions"),
    ("ucret", "fee"),
    ("uret", "generate"),
    ("ust", "parent"),
    ("uye", "member"),
    ("veri", "data"),
    ("yakilan", "burned"),
    ("yedek", "backup"),
    ("yetki", "authorization"),
    ("yok", "none"),
    ("yol", "path"),
    ("yukseklik", "height"),
    ("zaman", "time"),
    ("zarf", "envelope"),
    ("zincir", "chain"),
    ("zorluk", "difficulty"),
];

/// Wallet gateway seen by published pages: the helper script and endpoints on the site gateway, the page-side API
/// (`window.jj.istek`, `window.jj.dogrula`), and the status and error values pages receive. Pages already published
/// on the network depend on them.
pub const GATEWAY_PATHS: &[(&str, &str)] = &[("/.jj/cuzdan", "wallet requests (POST) and results (GET /<no>)"), ("/.jj/cuzdan.js", "page-side helper script"), ("/.jj/imza", "verify a signature"), ("/.jj/ag", "network info")];
pub const GATEWAY_API: &[(&str, &str)] = &[("istek", "ask the wallet for a job"), ("dogrula", "verify a signature")];
pub const GATEWAY_VALUES: &[(&str, &str)] = &[
    ("bekliyor", "waiting"), ("tamam", "done"), ("red", "rejected"), ("yok", "unknown request"), ("reddedildi", "rejected by the user"),
    ("kaynak", "bad origin"), ("site-yok", "no site"), ("bozuk", "malformed"), ("is", "unknown job"), ("odeme", "bad payment"),
    ("imza-metni", "bad text to sign"), ("cok-istek", "too many requests"), ("yol", "unknown path"), ("zaman-asimi", "timed out"), ("bilinmiyor", "not known whether it was done"), ("anahtar", "bad wallet key"),
];

/// File names inside an existing data directory (node, wallet and supervisor). Renaming them would orphan existing data.
pub const DATA_FILES: &[(&str, &str)] = &[
    ("zincir.jsonl", "chain"), ("zincir.jsonl.torn-<offset>", "a half-written last line cut off the chain file after a crash (the newest 5)"),
    ("zincir.jsonl.damaged", "a damaged chain file put aside by `jjnet repair-chain`"), ("kilit.json", "latest finality proof"), ("kimlik.json", "node identity key"), ("hizmet.jsonl", "sites, mailboxes, mail, binds"),
    ("zarflar.jsonl", "message envelopes"), ("saat.json", "clock correction"), ("dosya", "site files (directory)"), ("kapi-anahtari.txt", "wallet gateway key"),
    ("cuzdan.json", "keystore"), ("cuzdan-parola-unutuldu.json", "old keystore kept after a restore"), ("deneyici.json", "prober key"),
    ("bekci.json", "supervisor config"), ("bekci.txt", "supervisor log"), ("kazici.txt", "mining node log"), ("zincir", "default data directory of the node"),
    ("oy-kaydi.jsonl", "finality v2 vote log: every vote the node signed, fsynced before it is sent"),
    ("vote-log-marker.json", "count and hash of the vote log this node wrote last ({ address, count, hash, seen, state, why, floor }); never in a backup"),
    ("verified-chain.json", "which first part of the chain file this node has verified ({ bytes, sha256, refused, mac }, keyed with its identity); never in a backup"),
    ("zincir.jsonl.left-<height>", "the blocks, from that height on, of a branch the node gave up because it does not contain the entry checkpoint (pin.rs)"),
    ("join.json", "the entry checkpoint and the options kept by jjnet setup (join.rs)"),
    ("hizmet.jsonl.torn-<offset>", "a half-written last record cut off after a crash; the same for zarflar.jsonl"),
    ("hizmet.jsonl.damaged", "a record file with damaged lines, put aside when its whole lines were taken over; the same for zarflar.jsonl"),
    ("finality-halt.json", "a CONFLICTING FINALITY halt, and the operator's decision about it"),
    ("oy-kaydi.jsonl.torn-<offset>", "a half-written last line cut off the vote log after a crash"),
    ("noise-key.json", "node-to-node transport: the node's Noise static key ({ secret })"),
    ("peer-ids.json", "node-to-node transport: pinned peers (URL -> identity, identity -> Noise static key, last contact)"),
];

/// Supervisor config (`bekci.json`): keys and placeholders.
pub const SUPERVISOR_CONFIG: &[(&str, &str)] = &[
    ("kapi", "control port"), ("yedek", "daily backup on/off"), ("isler", "jobs"), ("ad", "job name"), ("komut", "program"), ("arg", "arguments"),
    ("kayit", "log file"), ("bekle", "restart delay"), ("nabiz", "heartbeat URL"), ("@jjag", "placeholder: this program"), ("@veri", "placeholder: the data directory"),
];

/// Rule keys before the English rename. `rules.json` replaced `kural.json`; an old file is converted once at startup.
pub const LEGACY_RULE_KEYS: &[(&str, &str)] = &[
    ("zamanliBoy", "timedHeight"),
    ("blokSuresi", "blockTime"),
    ("pencere", "window"),
    ("ilkIs", "initialWork"),
    ("puanBoyu", "scoreHeight"),
    ("ucretBoyu", "feeHeight"),
    ("enAzUcret", "minFee"),
    ("devirBoyu", "transferHeight"),
    ("zamanBoyu", "timeHeight"),
    ("ileriSinir", "futureLimit"),
    ("randomxBoyu", "randomxHeight"),
    ("randomxSurum", "randomxVersion"),
    ("randomxDonem", "randomxEpoch"),
    ("randomxGecikme", "randomxLag"),
    ("randomxIlkIs", "randomxInitialWork"),
    ("kilitUyeleri", "finalityMembers"),
    ("kilitEnAz", "finalityMin"),
    ("durumDerinligi", "stateDepth"),
    ("agImzaBoyu", "networkSigHeight"),
    ("deneyiciler", "probers"),
    ("ag", "network"),
];

/// Name of the rules file before the rename.
pub const LEGACY_RULES_FILE: &str = "kural.json";

/// If `rules` does not exist but the legacy rules file does, writes `rules` with the keys renamed.
/// The legacy file is left in place. Unknown keys are copied unchanged.
pub fn migrate_legacy_rules(data_dir: &Path, rules: &Path) {
    let old = data_dir.join(LEGACY_RULES_FILE);
    if rules.exists() || !old.exists() { return; }
    let v: Value = match std::fs::read_to_string(&old).ok().and_then(|s| serde_json::from_str(&s).ok()) { Some(v) => v, None => return };
    if let Some(o) = v.as_object() {
        let _ = crate::chain_file::replace(rules, Value::Object(rename_rule_keys(o)).to_string().as_bytes());
    }
}
pub fn rename_rule_keys(o: &Map<String, Value>) -> Map<String, Value> {
    o.iter().map(|(k, v)| (LEGACY_RULE_KEYS.iter().find(|(a, _)| a == k).map(|(_, b)| b.to_string()).unwrap_or_else(|| k.clone()), v.clone())).collect()
}
