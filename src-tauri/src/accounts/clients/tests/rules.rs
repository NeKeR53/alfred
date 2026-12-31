//! Les règles d’une requête, sans réseau.

use url::Url;

use crate::accounts::clients::{follows_redirect, proxy_exemptions};

#[test]
fn a_redirect_is_followed_only_on_the_first_origin_and_ten_times_at_most() {
    let url = |text: &str| Url::parse(text).unwrap();
    let first = url("https://api.example.com/a");
    assert!(follows_redirect(std::slice::from_ref(&first), &url("https://api.example.com/b")));
    assert!(!follows_redirect(std::slice::from_ref(&first), &url("http://api.example.com/b")));
    assert!(!follows_redirect(std::slice::from_ref(&first), &url("https://autre.example.com/b")));
    assert!(!follows_redirect(&vec![first.clone(); 10], &first));
    assert!(!follows_redirect(&[], &first));
}

#[test]
fn a_pac_proxy_never_takes_this_machine_nor_the_excluded_hosts() {
    assert_eq!(proxy_exemptions(None), "localhost,127.0.0.1,::1");
    assert_eq!(proxy_exemptions(Some(" *.interne ; <local>;;wiki ")), "localhost,127.0.0.1,::1,*.interne,wiki");
}
