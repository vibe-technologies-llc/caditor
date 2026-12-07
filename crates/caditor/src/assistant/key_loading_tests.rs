use std::collections::BTreeMap;

use caditor_ai::{ApiKey, ApiProvider};

use super::{Assistant, AssistantServices, KeySource, WorkerEvent};

fn loaded_without_keys() -> BTreeMap<ApiProvider, (ApiKey, KeySource)> {
    ApiProvider::ALL
        .into_iter()
        .map(|provider| (provider, (ApiKey::default(), KeySource::Missing)))
        .collect()
}

#[test]
fn keys_loaded_after_a_save_landed_keep_the_saved_key() {
    let mut assistant = Assistant::new(AssistantServices::without_files());

    let generation = assistant.keys_generation;
    let mut actions = Vec::new();

    assistant.edited_keys.insert(ApiProvider::Claude);
    assistant
        .events_tx
        .send(WorkerEvent::KeyUpdated {
            provider: ApiProvider::Claude,
            key: ApiKey::new("sk-ant-saved".to_owned()),
            source: KeySource::Keyring,
            notice: None,
        })
        .unwrap();
    assistant
        .events_tx
        .send(WorkerEvent::KeysLoaded {
            generation,
            loaded: loaded_without_keys(),
        })
        .unwrap();
    assistant.drain_events(&mut actions);

    assert_eq!(
        assistant.key_source(ApiProvider::Claude),
        KeySource::Keyring
    );
}

#[test]
fn keys_loaded_for_services_since_replaced_are_ignored() {
    let mut assistant = Assistant::new(AssistantServices::without_files());

    let stale = assistant.keys_generation;
    let mut actions = Vec::new();

    assistant.keys_generation += 1;
    assistant
        .events_tx
        .send(WorkerEvent::KeysLoaded {
            generation: stale,
            loaded: ApiProvider::ALL
                .into_iter()
                .map(|provider| {
                    (
                        provider,
                        (ApiKey::new("old".to_owned()), KeySource::Keyring),
                    )
                })
                .collect(),
        })
        .unwrap();
    assistant.drain_events(&mut actions);

    assert_eq!(
        assistant.key_source(ApiProvider::Claude),
        KeySource::Missing
    );
}

#[test]
fn keys_loaded_fill_the_keys_nobody_edited() {
    let mut assistant = Assistant::new(AssistantServices::without_files());

    let generation = assistant.keys_generation;
    let mut actions = Vec::new();

    assistant
        .events_tx
        .send(WorkerEvent::KeysLoaded {
            generation,
            loaded: ApiProvider::ALL
                .into_iter()
                .map(|provider| {
                    (
                        provider,
                        (ApiKey::new("kept".to_owned()), KeySource::Keyring),
                    )
                })
                .collect(),
        })
        .unwrap();
    assistant.drain_events(&mut actions);

    assert_eq!(
        assistant.key_source(ApiProvider::Claude),
        KeySource::Keyring
    );
}
