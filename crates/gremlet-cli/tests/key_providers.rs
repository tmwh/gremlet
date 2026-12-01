//! The platform accepts an organization's oh-my-pi key only for a provider the oh-my-pi adapter
//! can give a key to (section 10.4). The CLI wires the adapters, so it holds both lists.

use gremlet_core::model::Harness;

#[test]
fn an_oh_my_pi_key_is_accepted_only_for_a_provider_the_adapter_can_give_it_to() {
    let injected: Vec<&str> = gremlet_harness_omp::KEY_VARIABLES
        .iter()
        .map(|(provider, _)| *provider)
        .collect();
    assert_eq!(Harness::OhMyPi.key_providers(), injected.as_slice());
}
