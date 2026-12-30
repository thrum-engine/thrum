use super::{Intent, MatchConnection, SessionSnapshot, SessionState};
use crate::game::multiplayer::{
    closing::CloseReason,
    screen::{Session, SessionRequests},
};

#[test]
fn retry_uses_what_this_view_saw_and_a_refused_frame_loses_its_requests() {
    let mut link = MatchConnection {
        enabled: true,
        last_ask: Some(Intent::Join("east".into())),
        ..MatchConnection::default()
    };
    let mut east = SessionSnapshot::default();
    let mut west = SessionSnapshot::default();
    link.close(CloseReason::Unreadable);
    link.publish(&mut east);
    link.last_ask = Some(Intent::Join("west".into()));
    link.close(CloseReason::Untrusted);
    link.publish(&mut west);

    let mut east_requests = SessionRequests::default();
    let west_requests = SessionRequests::default();
    east_requests
        .dropped_ticket
        .get_mut()
        .replace("dropped".into());
    let saved = east_requests.begin_requests();
    let mut first = Session::frame(&east, &east_requests);
    let second = Session::frame(&west, &west_requests);
    assert_eq!(first.retry_label(), Some("Join again"));
    assert_eq!(second.retry_label(), None);
    assert_eq!(first.dropped_ticket().as_deref(), Some("dropped"));
    first.retry();
    first.copy_ticket("copy");
    assert_eq!(
        *east_requests.intent.borrow(),
        Some(Intent::Join("east".into()))
    );
    assert!(west_requests.intent.borrow().is_none());
    assert!(west_requests.ticket_copy.borrow().is_none());

    east_requests.reject_requests(saved);
    assert!(east_requests.intent.get_mut().is_none());
    assert!(east_requests.ticket_copy.get_mut().is_none());
    assert_eq!(
        east_requests.dropped_ticket.get_mut().as_deref(),
        Some("dropped")
    );
    link.state = SessionState::Playing;
    link.publish(&mut east);
    assert_eq!(east.state, SessionState::Playing);
    assert!(west.is_closed());
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
#[test]
fn a_steady_lobby_reuses_its_ticket_invite_and_retry() {
    let invite = crate::Invite::new("ABCDEFGH", Some("https://example.test/"));
    let mut link = MatchConnection {
        enabled: true,
        state: SessionState::Hosting {
            ticket: Some("ticket".into()),
            invite: Some(invite.clone()),
            players: 2,
        },
        invite: Some(invite),
        last_ticket: Some("prior".into()),
        ..MatchConnection::default()
    };
    let mut view = SessionSnapshot::default();
    let mut steady = |link: &MatchConnection| {
        link.publish(&mut view);
        let ((), work) = thrum_test_support::allocations::count(|| {
            for _ in 0..1024 {
                link.publish(std::hint::black_box(&mut view));
            }
        });
        assert_eq!(work.count, 0, "{work:?}");
        assert_eq!(view.state, link.state);
    };
    steady(&link);
    link.close(CloseReason::Unreadable);
    link.last_ask = Some(Intent::Join("ABCDEFGH".into()));
    steady(&link);
}
