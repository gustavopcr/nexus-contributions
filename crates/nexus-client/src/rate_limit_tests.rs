use super::*;

fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

#[test]
fn a_429_holds_for_its_retry_after() {
    let refused = headers(&[
        ("Retry-After", "7"),
        ("RateLimit-Reset", "9"),
        ("RateLimit-Remaining", "0"),
    ]);
    assert_eq!(hold_for(429, &refused), Some(Duration::from_secs(7)));
}

#[test]
fn a_429_without_retry_after_holds_until_the_reset_or_a_second() {
    assert_eq!(
        hold_for(429, &headers(&[("ratelimit-reset", "12")])),
        Some(Duration::from_secs(12))
    );
    assert_eq!(hold_for(429, &[]), Some(DEFAULT_HOLD));
    // A date is not seconds: the reset, else the default.
    let dated = headers(&[("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT")]);
    assert_eq!(hold_for(429, &dated), Some(DEFAULT_HOLD));
}

#[test]
fn the_last_call_in_a_window_holds_the_next_until_the_reset() {
    let last = headers(&[("RateLimit-Remaining", "0"), ("RateLimit-Reset", "20")]);
    assert_eq!(hold_for(200, &last), Some(Duration::from_secs(20)));
    let left = headers(&[("RateLimit-Remaining", "3"), ("RateLimit-Reset", "20")]);
    assert_eq!(hold_for(200, &left), None, "calls are left");
    assert_eq!(hold_for(200, &[]), None, "a Gateway without the headers holds nothing");
    assert_eq!(
        hold_for(503, &headers(&[("Retry-After", "5")])),
        None,
        "only a 429 names a hold"
    );
}

#[test]
fn a_hold_is_at_most_a_minute() {
    assert_eq!(hold_for(429, &headers(&[("Retry-After", "3600")])), Some(MAX_HOLD));
}

#[test]
fn one_credential_on_one_gateway_shares_one_hold() {
    let base = "http://hold.test:1";
    Hold::of(base, Some("nx_a")).extend(Duration::from_secs(30));
    assert!(
        Hold::of(base, Some("nx_a")).left().is_some(),
        "another client of the same key waits"
    );
    assert_eq!(
        Hold::of(base, Some("nx_b")).left(),
        None,
        "another key has its own window"
    );
    assert_eq!(Hold::of("http://other.test:1", Some("nx_a")).left(), None);
    assert_eq!(Hold::of(base, None).left(), None, "no credential, no shared hold");
}

#[test]
fn clones_share_one_hold_and_a_longer_one_wins() {
    let hold = Hold::default();
    assert_eq!(hold.left(), None);
    let clone = hold.clone();
    clone.extend(Duration::from_secs(30));
    assert!(hold.left().is_some_and(|left| left > Duration::from_secs(29)));
    hold.extend(Duration::from_secs(1));
    assert!(
        clone.left().is_some_and(|left| left > Duration::from_secs(29)),
        "a shorter hold does not cut a longer one"
    );
}

#[tokio::test(start_paused = true)]
async fn async_wait_observes_a_later_reset() {
    let hold = Hold::default();
    let other = hold.clone();
    hold.extend(Duration::from_millis(100));
    let mut waiting = std::pin::pin!(hold.wait());
    assert!(futures::poll!(&mut waiting).is_pending());

    other.learn(429, &headers(&[("Retry-After", "1")]));
    tokio::time::advance(Duration::from_millis(100)).await;
    assert!(
        futures::poll!(&mut waiting).is_pending(),
        "waiter returned at the first deadline"
    );
    waiting.await;
    assert_eq!(hold.left(), None, "async waiter returned during the extended hold");
}

#[cfg(feature = "blocking")]
pub(super) mod blocking {
    use super::*;
    use crate::{ClientOptions, blocking::Client};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{self, Receiver, Sender};

    #[derive(Debug, PartialEq)]
    enum Event {
        Sleep(Duration),
        Request(Option<Duration>),
    }

    // Only the scoped request replaces the blocking sleeper. The timeout guards against deadlock.
    tokio::task_local! {
        static SLEEP: (Sender<Event>, Receiver<()>);
    }
    const TIMEOUT: Duration = Duration::from_secs(10);

    pub(crate) fn sleep_for_hold(left: Duration) {
        SLEEP
            .try_with(|(events, wake)| {
                events.send(Event::Sleep(left)).expect("report sleep");
                wake.recv_timeout(TIMEOUT).expect("wake client");
            })
            .unwrap_or_else(|_| std::thread::sleep(left));
    }

    #[tokio::test(start_paused = true)]
    async fn blocking_request_observes_a_later_reset() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let mut options = ClientOptions::new(&url);
        options.api_key = Some("nx_test".into());
        options.retry = false;
        let hold = Hold::of(&url, options.api_key.as_deref());
        hold.extend(Duration::from_millis(100));

        let (events, observed) = mpsc::channel();
        let (resume, wake) = mpsc::channel();
        let server_hold = hold.clone();
        let requests = events.clone();
        // The server must read the same paused clock as the client and the test.
        let runtime = tokio::runtime::Handle::current();
        let server = std::thread::spawn(move || {
            let _guard = runtime.enter();
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0; 4096];
            assert!(stream.read(&mut buf).expect("request") > 0);
            requests
                .send(Event::Request(server_hold.left()))
                .expect("report request");
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .expect("reply");
        });
        let client = tokio::task::spawn_blocking(move || {
            SLEEP.sync_scope((events, wake), || {
                Client::new(options).get("/v1/other").expect("response")
            })
        });

        let next = || observed.recv_timeout(TIMEOUT).expect("sleep or request");
        assert_eq!(next(), Event::Sleep(Duration::from_millis(100)));
        hold.learn(429, &headers(&[("Retry-After", "1")]));
        tokio::time::advance(Duration::from_millis(100)).await;
        resume.send(()).expect("wake at first deadline");
        assert_eq!(next(), Event::Sleep(Duration::from_millis(900)));
        tokio::time::advance(Duration::from_millis(900)).await;
        resume.send(()).expect("wake at extended deadline");
        assert_eq!(next(), Event::Request(None));
        client.await.expect("client");
        server.join().expect("server");
    }
}
