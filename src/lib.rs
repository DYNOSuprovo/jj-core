//! JJ core: consensus rules, node, wallet and services.
//! Check: the `verify-chain` program verifies the live chain from start to end.
pub mod client;
pub mod supervisor;
pub mod wallet;
pub mod wallet_cli;
pub mod history;            // jjnet history
mod hidden_input;
pub mod prober;
pub mod probes;
pub mod node;
pub mod p2p;
pub mod rules;
pub mod join;
pub mod pin;
pub mod pmap;
pub mod setup;
pub mod stop;                 // jjnet stop
pub mod strict;
pub mod sshsig;
pub mod own_console;
pub mod own_folders;
pub mod double_click;
#[cfg(jj_picture)]
pub mod picture;            // the desktop program (picture/)
pub mod peers;
pub mod names;                // looking up a peer's name, with an end
pub mod services;
pub mod version;
pub mod wire;
pub mod bridge;
pub mod randomx;
pub mod blocks;
pub mod chain;
pub mod headers;
pub mod finality;
pub mod votelog;
pub mod final_claims;
pub mod early_sigs;
pub mod resync;
pub mod chain_file;
pub mod verified;
pub mod appends;
pub mod bond;
pub mod swap;
pub mod deal;
pub mod other;
pub mod offers;
pub mod takes;
pub mod nimiq;
pub mod xrp;
pub mod swap_run;
