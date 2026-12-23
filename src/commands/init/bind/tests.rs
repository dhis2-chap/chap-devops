use super::*;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

#[test]
fn a_new_env_is_for_this_machine_unless_something_names_an_address() {
    let mut components = Components::default();
    assert_eq!(for_new_env(None, None, &components), ip("127.0.0.1"));
    let old = Some(ip("10.0.0.7"));
    assert_eq!(for_new_env(None, old, &components), ip("10.0.0.7"));
    assert_eq!(for_new_env(Some(ip("::1")), old, &components), ip("::1"));

    // A chap-core elsewhere has to reach the models.
    let mut external = crate::components::external_chap_core("http://chap.example.org").unwrap();
    external.models_host = "models.example.org".into();
    components.chap_core_external = Some(external);
    assert_eq!(for_new_env(None, None, &components), ip("0.0.0.0"));
}
