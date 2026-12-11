//! JJ node (node only). In the single program: jjnet node ...
fn main() {
    jj_core::node::run(jj_core::node::options(std::env::args().skip(1).collect()));
}
