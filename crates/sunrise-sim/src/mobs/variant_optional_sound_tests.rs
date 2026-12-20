use super::*;
use serde_json::json;

fn one_sound(_key: &str, value: &Value) -> Result<(String, Tag), String> {
    decode_prepared_sound_holder("sound", value)
}

#[test]
fn animal_sound_variants_preserve_missing_events_through_network_nbt() {
    let (wolf, wolf_tag) = WolfSoundVariant::decode_with(
        &json!({"adult_sounds": {"ambient_sound": "test:wolf"}, "baby_sounds": {}}),
        one_sound,
    )
    .unwrap();
    assert_eq!(wolf.sound(false, "ambient"), Some("test:wolf"));
    assert_eq!(wolf.sound(false, "death"), None);
    let wolf = WolfSoundVariant::decode_network_nbt(&wolf_tag).unwrap();
    assert_eq!(wolf.sound(true, "step"), None);

    let (cat, cat_tag) = CatSoundVariant::decode_with(
        &json!({"adult_sounds": {"hiss_sound": "test:cat"}, "baby_sounds": {}}),
        one_sound,
    )
    .unwrap();
    assert_eq!(cat.sound(false, "hiss"), Some("test:cat"));
    assert_eq!(cat.sound(false, "ambient"), None);
    let cat = CatSoundVariant::decode_network_nbt(&cat_tag).unwrap();
    assert_eq!(cat.sound(true, "purr"), None);

    let (pig, pig_tag) = PigSoundVariant::decode_with(
        &json!({"adult_sounds": {"eat_sound": "test:pig"}, "baby_sounds": {}}),
        one_sound,
    )
    .unwrap();
    assert_eq!(pig.sound(false, "eat"), Some("test:pig"));
    assert_eq!(pig.sound(false, "hurt"), None);
    let pig = PigSoundVariant::decode_network_nbt(&pig_tag).unwrap();
    assert_eq!(pig.sound(true, "ambient"), None);

    let (cow, cow_tag) =
        CowSoundVariant::decode_with(&json!({"ambient_sound": "test:cow"}), one_sound).unwrap();
    assert_eq!(cow.sound("ambient"), Some("test:cow"));
    assert_eq!(cow.sound("death"), None);
    let cow = CowSoundVariant::decode_network_nbt(&cow_tag).unwrap();
    assert_eq!(cow.sound("step"), None);

    let (chicken, chicken_tag) = ChickenSoundVariant::decode_with(
        &json!({"adult_sounds": {"step_sound": "test:chicken"}, "baby_sounds": {}}),
        one_sound,
    )
    .unwrap();
    assert_eq!(chicken.sound(false, "step"), Some("test:chicken"));
    assert_eq!(chicken.sound(false, "death"), None);
    let chicken = ChickenSoundVariant::decode_network_nbt(&chicken_tag).unwrap();
    assert_eq!(chicken.sound(true, "ambient"), None);
}

#[test]
fn every_animal_event_is_independently_optional_for_adult_and_baby_sets() {
    // Each adult has exactly one event, while each baby has none. This proves
    // both partial decoding and that absent siblings survive the wire codec.
    let (chicken, tag) = ChickenSoundVariant::decode_with(
        &json!({
            "adult_sounds": {"ambient_sound": "test:chicken_ambient"},
            "baby_sounds": {"step_sound": "test:chicken_baby_step"}
        }),
        one_sound,
    )
    .unwrap();
    let chicken = ChickenSoundVariant::decode_network_nbt(&tag).unwrap();
    assert_eq!(
        chicken.sound(false, "ambient"),
        Some("test:chicken_ambient")
    );
    assert_eq!(chicken.sound(false, "hurt"), None);
    assert_eq!(chicken.sound(true, "step"), Some("test:chicken_baby_step"));
    assert_eq!(chicken.sound(true, "death"), None);

    let (_, tag) = PigSoundVariant::decode_with(
        &json!({
            "adult_sounds": {"death_sound": "test:pig_death"},
            "baby_sounds": {"ambient_sound": "test:pig_baby_ambient"}
        }),
        one_sound,
    )
    .unwrap();
    let pig = PigSoundVariant::decode_network_nbt(&tag).unwrap();
    assert_eq!(pig.sound(false, "death"), Some("test:pig_death"));
    assert_eq!(pig.sound(false, "hurt"), None);
    assert_eq!(pig.sound(true, "ambient"), Some("test:pig_baby_ambient"));
    assert_eq!(pig.sound(true, "step"), None);

    let (_, tag) = WolfSoundVariant::decode_with(
        &json!({
            "adult_sounds": {"hurt_sound": "test:wolf_hurt"},
            "baby_sounds": {"death_sound": "test:wolf_baby_death"}
        }),
        one_sound,
    )
    .unwrap();
    let wolf = WolfSoundVariant::decode_network_nbt(&tag).unwrap();
    assert_eq!(wolf.sound(false, "hurt"), Some("test:wolf_hurt"));
    assert_eq!(wolf.sound(false, "step"), None);
    assert_eq!(wolf.sound(true, "death"), Some("test:wolf_baby_death"));
    assert_eq!(wolf.sound(true, "ambient"), None);

    let (_, tag) = CatSoundVariant::decode_with(
        &json!({
            "adult_sounds": {"purr_sound": "test:cat_purr"},
            "baby_sounds": {"hiss_sound": "test:cat_baby_hiss"}
        }),
        one_sound,
    )
    .unwrap();
    let cat = CatSoundVariant::decode_network_nbt(&tag).unwrap();
    assert_eq!(cat.sound(false, "purr"), Some("test:cat_purr"));
    assert_eq!(cat.sound(false, "ambient"), None);
    assert_eq!(cat.sound(true, "hiss"), Some("test:cat_baby_hiss"));

    let (_, tag) = CowSoundVariant::decode_with(
        &json!({"hurt_sound": "test:cow_hurt", "step_sound": "test:cow_step"}),
        one_sound,
    )
    .unwrap();
    let cow = CowSoundVariant::decode_network_nbt(&tag).unwrap();
    assert_eq!(cow.sound("hurt"), Some("test:cow_hurt"));
    assert_eq!(cow.sound("step"), Some("test:cow_step"));
    assert_eq!(cow.sound("ambient"), None);
}
