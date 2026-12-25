use super::*;

const NOW: u64 = 1_798_200_000;
const CODE: &str = "K7MQ4-XP2RT9";

fn pair() -> (InviteKey, String) {
    let key = InviteKey::new().unwrap();
    let public = key.public();
    (key, public)
}

#[test]
fn a_sealed_invite_opens_for_its_friend_only() {
    let (ana, ana_public) = pair();
    let sealed = seal(&ana_public, "robin", "ana", CODE, NOW).unwrap();
    assert_eq!(URL_SAFE_NO_PAD.decode(&sealed).unwrap().len(), SEALED_LEN);
    assert_eq!(sealed.len(), SEALED_TEXT_LEN);
    assert!(sealed.len() <= 256, "Beta's limit");
    assert_eq!(
        ana.open(&sealed, "robin", "ana", NOW).unwrap().as_str(),
        CODE
    );
    // Another Banana's key, even of the same person, opens nothing.
    let (other, _) = pair();
    assert!(other.open(&sealed, "robin", "ana", NOW).is_none());
}

#[test]
fn every_invite_has_the_same_length() {
    let (_, public) = pair();
    let short = seal(&public, "ab", "cd", CODE, NOW).unwrap();
    let long = seal(
        &public,
        "abcdefghij0123456789",
        "zyxwvutsrq_987654321",
        CODE,
        NOW,
    )
    .unwrap();
    assert_eq!(short.len(), long.len());
    // Two seals of the same invite differ: a new one-time key each time.
    assert_ne!(
        seal(&public, "ab", "cd", CODE, NOW),
        seal(&public, "ab", "cd", CODE, NOW)
    );
}

#[test]
fn the_names_must_be_the_ones_the_server_named() {
    let (ana, public) = pair();
    let sealed = seal(&public, "robin", "ana", CODE, NOW).unwrap();
    assert!(
        ana.open(&sealed, "mila", "ana", NOW).is_none(),
        "another sender"
    );
    assert!(
        ana.open(&sealed, "robin", "jonas", NOW).is_none(),
        "meant for someone else"
    );
}

#[test]
fn an_old_or_far_off_invite_is_dropped() {
    let (ana, public) = pair();
    let sealed = seal(&public, "robin", "ana", CODE, NOW).unwrap();
    assert!(
        ana.open(&sealed, "robin", "ana", NOW + LIFETIME_SECS + 30)
            .is_some(),
        "clock slack"
    );
    assert!(
        ana.open(
            &sealed,
            "robin",
            "ana",
            NOW + LIFETIME_SECS + CLOCK_SLACK_SECS
        )
        .is_none()
    );
    let later = seal(&public, "robin", "ana", CODE, NOW + 3600).unwrap();
    assert!(
        ana.open(&later, "robin", "ana", NOW).is_none(),
        "sealed an hour ahead"
    );
}

#[test]
fn a_changed_byte_or_a_bad_shape_opens_nothing() {
    let (ana, public) = pair();
    let sealed = seal(&public, "robin", "ana", CODE, NOW).unwrap();
    let bytes = URL_SAFE_NO_PAD.decode(&sealed).unwrap();
    for at in [0, KEY_LEN, KEY_LEN + 10, SEALED_LEN - 1] {
        let mut changed = bytes.clone();
        changed[at] ^= 1;
        assert!(
            ana.open(&URL_SAFE_NO_PAD.encode(&changed), "robin", "ana", NOW)
                .is_none(),
            "byte {at}"
        );
    }
    assert!(
        ana.open(
            &URL_SAFE_NO_PAD.encode(&bytes[..SEALED_LEN - 1]),
            "robin",
            "ana",
            NOW
        )
        .is_none()
    );
    assert!(
        ana.open(&format!("{sealed}AA"), "robin", "ana", NOW)
            .is_none()
    );
    assert!(ana.open("not base64 !", "robin", "ana", NOW).is_none());
    assert!(ana.open(&"A".repeat(10_000), "robin", "ana", NOW).is_none());
}

#[test]
fn bad_keys_names_and_codes_are_refused_before_sealing() {
    let (_, public) = pair();
    assert!(
        seal(
            &URL_SAFE_NO_PAD.encode([0u8; 32]),
            "robin",
            "ana",
            CODE,
            NOW
        )
        .is_none(),
        "zero key"
    );
    assert!(seal(&public[..42], "robin", "ana", CODE, NOW).is_none());
    assert!(
        seal(&public, "Robin", "ana", CODE, NOW).is_none(),
        "not a username"
    );
    assert!(seal(&public, "robin", "a", CODE, NOW).is_none());
    assert!(seal(&public, "robin", &"a".repeat(21), CODE, NOW).is_none());
    assert!(
        seal(&public, "robin", "ana", "K7MQ4-XP2RT", NOW).is_none(),
        "not a code"
    );
    assert!(parse_key(&"A".repeat(44)).is_none());
    // Low-order points give an all-zero shared secret: nothing is sealed to them.
    let mut one = [0u8; 32];
    one[0] = 1;
    assert!(
        seal(&URL_SAFE_NO_PAD.encode(one), "robin", "ana", CODE, NOW).is_none(),
        "order 1"
    );
    let order8 = [
        0xe0, 0xeb, 0x7a, 0x7c, 0x3b, 0x41, 0xb8, 0xae, 0x16, 0x56, 0xe3, 0xfa, 0xf1, 0x9f, 0xc4,
        0x6a, 0xda, 0x09, 0x8d, 0xeb, 0x9c, 0x32, 0xb1, 0xfd, 0x86, 0x62, 0x05, 0x16, 0x5f, 0x49,
        0xb8, 0x00,
    ];
    assert!(
        seal(&URL_SAFE_NO_PAD.encode(order8), "robin", "ana", CODE, NOW).is_none(),
        "order 8"
    );
}

#[test]
fn the_key_keeps_its_private_half_out_of_debug() {
    let (ana, _) = pair();
    assert_eq!(format!("{ana:?}"), "InviteKey(..)");
}
