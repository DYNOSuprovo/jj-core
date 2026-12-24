//! Is a text seen exactly as it is? What a site wants to have signed or sent is refused otherwise. The window that asks the user has the same rule and the same list
//! (picture/unseen.h, picture/wallet.h `aynenGorunur`); here it holds for whoever calls the wallet program.
use std::sync::OnceLock;

fn list() -> &'static [(u32, u32, u8)] {
    static L: OnceLock<Vec<(u32, u32, u8)>> = OnceLock::new();
    L.get_or_init(|| include_str!("../../picture/unseen.h").lines().filter(|l| l.starts_with('{')).map(|l| {
        let n: Vec<u32> = l.trim_matches(|c| "{}, \r".contains(c)).split(", ").map(|x| x.strip_prefix("0x").map_or_else(|| x.parse(), |h| u32::from_str_radix(h, 16)).expect("picture/unseen.h")).collect();
        (n[0], n[1], n[2] as u8)
    }).collect())
}
fn kind(c: char) -> Option<u8> { let c = c as u32; list().iter().find(|(a, b, _)| (*a..=*b).contains(&c)).map(|x| x.2) }
/// `lines`: may it have several. A text is written in one direction only: with letters from right to left nothing else stands but spaces and plain punctuation,
/// so the order on the screen is the order of the text.
pub(super) fn exactly(text: &str, lines: bool) -> bool {
    let kinds: Vec<Option<u8>> = text.chars().map(kind).collect();
    if text.chars().any(|c| c == '\r' || c == '\t' || (c == '\n' && !lines)) || kinds.iter().any(|k| matches!(k, Some(0 | 1 | 3))) { return false; }
    !kinds.contains(&Some(2)) || text.chars().zip(&kinds).all(|(c, k)| *k == Some(2) || " \n.,!?:;'\"-".contains(c))
}
#[cfg(test)]
mod tests {
    use super::{exactly, list};
    #[test]
    fn the_list_is_read_whole() { assert!(list().len() == 44 && list().iter().all(|(a, b, k)| a <= b && *k < 4)); }
    #[test]
    fn a_text_is_seen_as_it_is_or_refused() {
        for t in ["Login", "Merhaba, ça va? 12,5 – 日本語", "a\nb", "שלום, עולם", "سلام", "\u{1D11E}"] { assert!(exactly(t, true), "{t:?}"); }
        for t in ["a\rb", "a\tb", "a\u{200b}b", "a\u{338}b", "a\u{70f}b", "a\u{fffc}b", "a\u{ffff}b", "\u{1107F}", "a\u{a0}b", "a\u{3000}b", "a\u{2003}b", "\u{1BCA0}", "\u{1BCA3}", "\u{1D159}", "\u{1D173}", "\u{E0041}", "\u{202e}ab", "\u{e000}", "pay שלום", "שלום 100", "١٠٠", "سلام (x)"] { assert!(!exactly(t, true), "{t:?}"); }
        assert!(!exactly("a\nb", false));
    }
}
