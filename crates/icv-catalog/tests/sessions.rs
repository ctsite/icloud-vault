//! Web sessions and the second factor, as the server uses them.

mod common;

use common::*;
use icv_catalog::time::now_ms;
use icv_catalog::*;

#[test]
fn rotating_a_session_retires_the_old_cookie() {
    let w = world();
    let now = now_ms();
    let mut wr = w.cat.writer().unwrap();
    let s = wr
        .create_session(
            w.bob,
            b"first",
            true,
            now + HOUR,
            Some("192.0.2.9"),
            Some("ua"),
            now,
        )
        .unwrap();
    // Elevating a session that still waits for its second factor fails.
    assert!(matches!(
        wr.rotate_session(s, b"second", false, Some(now + HOUR), now),
        Err(Error::NotFound(_))
    ));
    wr.rotate_session(s, b"second", true, None, now).unwrap();
    drop(wr);
    let r = w.cat.reader().unwrap();
    assert!(r.session_by_token(b"first").unwrap().is_none());
    let session = r.session_by_token(b"second").unwrap().unwrap();
    assert!(!session.mfa_pending);
    assert_eq!(session.ip.as_deref(), Some("192.0.2.9"));
    assert_eq!(session.user_agent.as_deref(), Some("ua"));
    assert!(r.viewer_for_session(b"second").unwrap().is_some());
    drop(r);
    let mut wr = w.cat.writer().unwrap();
    wr.rotate_session(s, b"third", false, Some(now + HOUR), now)
        .unwrap();
    drop(wr);
    let r = w.cat.reader().unwrap();
    let session = r.session_by_token(b"third").unwrap().unwrap();
    assert_eq!(session.elevated_until, Some(now + HOUR));
    // Another session's cookie cannot be taken over.
    drop(r);
    let mut wr = w.cat.writer().unwrap();
    wr.create_session(w.alice, b"alice", false, now + HOUR, None, None, now)
        .unwrap();
    assert!(matches!(
        wr.rotate_session(s, b"alice", false, None, now),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn users_sign_out_only_their_own_sessions_and_the_oldest_go_first() {
    let w = world();
    let now = now_ms();
    let mut wr = w.cat.writer().unwrap();
    let mut bobs = Vec::new();
    for i in 0..5u8 {
        bobs.push(
            wr.create_session(
                w.bob,
                &[b'b', i],
                false,
                now + HOUR,
                None,
                None,
                now + i64::from(i),
            )
            .unwrap(),
        );
    }
    let alices = wr
        .create_session(w.alice, b"a", false, now + HOUR, None, None, now)
        .unwrap();
    assert!(!wr.delete_user_session(w.bob, alices).unwrap());
    assert!(wr.delete_user_session(w.bob, bobs[4]).unwrap());
    assert_eq!(wr.trim_user_sessions(w.bob, 2).unwrap(), 2);
    drop(wr);
    let left: Vec<SessionId> = w
        .cat
        .reader()
        .unwrap()
        .sessions(w.bob)
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(left, vec![bobs[3], bobs[2]]);
    assert_eq!(w.cat.reader().unwrap().sessions(w.alice).unwrap().len(), 1);
}

#[test]
fn a_confirmed_second_factor_is_not_replaced_by_starting_over() {
    let w = world();
    let mut wr = w.cat.writer().unwrap();
    wr.set_totp_secret(w.bob, b"one", "k", T0).unwrap();
    // Unconfirmed: starting over replaces it.
    wr.set_totp_secret(w.bob, b"two", "k", T0).unwrap();
    assert!(wr.use_totp_step(w.bob, 10, T0).unwrap());
    assert!(matches!(
        wr.set_totp_secret(w.bob, b"three", "k", T0),
        Err(Error::Conflict(_))
    ));
    drop(wr);
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .totp_secret(w.bob)
            .unwrap()
            .unwrap()
            .secret,
        b"two"
    );
    let mut wr = w.cat.writer().unwrap();
    wr.replace_recovery_codes(w.bob, &[b"a".to_vec(), b"b".to_vec()], T0)
        .unwrap();
    assert!(wr.use_recovery_code(w.bob, b"a", T0).unwrap());
    drop(wr);
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .recovery_codes_remaining(w.bob)
            .unwrap(),
        1
    );
    let mut wr = w.cat.writer().unwrap();
    wr.remove_totp(&Actor::user(w.bob), w.bob, T0).unwrap();
    wr.set_totp_secret(w.bob, b"three", "k", T0).unwrap();
    drop(wr);
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .recovery_codes_remaining(w.bob)
            .unwrap(),
        0
    );
}
