use super::*;

const SHOWN: &str = "/art/0123456789abcdef0123456789abcdef.jpg";
const LARGE: &str = "/art/fedcba9876543210fedcba9876543210.jpg";

fn ask_hires(router: &mut Router, id: u32, path: &str) -> Vec<Outbound> {
    router.relay_with_id(
        id,
        Inbound::AppleHiResArt {
            art_url: path.to_owned(),
        },
    )
}

fn hires_done(router: &mut Router, request: u32, path: &str, hires: &str) -> Vec<Outbound> {
    router.apple_event(AppleEvent::HiResArt {
        request,
        path: path.to_owned(),
        hires_path: hires.to_owned(),
    })
}

#[test]
fn a_large_cover_is_asked_for_by_its_shown_path_and_answered_once_for_that_request() {
    let (mut router, _) = router();
    assert!(ask_hires(&mut router, 3, SHOWN).is_empty());
    assert_eq!(
        router.take_apple_requests(),
        [AppleRequest::HiResArt {
            request: 3,
            path: SHOWN.into()
        }]
    );
    // An answer for another request, or for another path, is not passed on and leaves the request waiting.
    assert!(hires_done(&mut router, 4, SHOWN, LARGE).is_empty());
    assert!(hires_done(&mut router, 3, LARGE, LARGE).is_empty());
    let out = hires_done(&mut router, 3, SHOWN, LARGE);
    assert!(
        matches!(
            out.as_slice(),
            [Outbound::AppleHiResArt { request: 3, art_url, hires_url }]
                if art_url == SHOWN && hires_url == LARGE
        ),
        "{out:?}"
    );
    // Answered once: a second answer for the same request is dropped.
    assert!(hires_done(&mut router, 3, SHOWN, LARGE).is_empty());
    // A worker answer that is not a local art path is never handed to the page.
    assert!(ask_hires(&mut router, 5, SHOWN).is_empty());
    router.take_apple_requests();
    assert!(
        hires_done(
            &mut router,
            5,
            SHOWN,
            "https://is1-ssl.mzstatic.com/image/thumb/a/b/10000x10000-999.jpg"
        )
        .is_empty()
    );
    assert!(hires_done(&mut router, 5, SHOWN, LARGE).is_empty());
    // A failure ends the request quietly: the page keeps its thumbnail, and a late answer is dropped.
    assert!(ask_hires(&mut router, 6, SHOWN).is_empty());
    router.take_apple_requests();
    assert!(
        router
            .apple_event(AppleEvent::HiResArtFailed { request: 6 })
            .is_empty()
    );
    assert!(hires_done(&mut router, 6, SHOWN, LARGE).is_empty());
}

#[test]
fn large_cover_requests_need_a_connection_a_local_path_and_stay_bounded() {
    let (mut router, _) = router();
    // Not a path the host issues: nothing is sent and nothing waits.
    for bad in [
        "https://is1-ssl.mzstatic.com/image/thumb/a/b/300x300bb.jpg",
        "/art/0123456789ABCDEF0123456789ABCDEF.jpg",
        "/art/../x.jpg",
    ] {
        assert!(ask_hires(&mut router, 1, bad).is_empty());
    }
    assert!(router.take_apple_requests().is_empty());
    // Only the newest requests wait: the oldest ones are forgotten and their late answers are dropped.
    for id in 10..10 + APPLE_HIRES_REQUESTS as u32 + 2 {
        assert!(ask_hires(&mut router, id, SHOWN).is_empty());
    }
    assert_eq!(router.take_apple_requests().len(), APPLE_HIRES_REQUESTS + 2);
    assert!(hires_done(&mut router, 10, SHOWN, LARGE).is_empty());
    assert!(hires_done(&mut router, 11, SHOWN, LARGE).is_empty());
    assert_eq!(hires_done(&mut router, 12, SHOWN, LARGE).len(), 1);
    // Signing out forgets every waiting request: a late answer for the old account is not passed on.
    assert!(ask_hires(&mut router, 30, SHOWN).is_empty());
    router.relay_with_id(31, Inbound::AppleSignOut);
    router.take_apple_requests();
    assert!(hires_done(&mut router, 30, SHOWN, LARGE).is_empty());
    // Not connected: nothing is asked.
    router.apple_event(AppleEvent::Status {
        state: AppleState::Recovering,
        reason: None,
    });
    assert!(ask_hires(&mut router, 32, SHOWN).is_empty());
    assert!(router.take_apple_requests().is_empty());
}
