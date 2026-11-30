//! Proves that the Postgres instance in `DATABASE_URL` is reachable, so that the
//! test job's database wiring is known to work before the first query exists.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);
const SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 4, 210, 22, 47];

#[test]
fn postgres_answers_an_ssl_request() {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        assert!(
            std::env::var_os("CI").is_none(),
            "DATABASE_URL must be set in CI"
        );
        eprintln!("DATABASE_URL is not set; skipping");
        return;
    };
    let authority = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?']).next().unwrap_or(rest))
        .expect("DATABASE_URL has a scheme");
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let address = if host.contains(':') {
        host.to_owned()
    } else {
        format!("{host}:5432")
    };
    let socket = address
        .to_socket_addrs()
        .expect("the host in DATABASE_URL resolves")
        .next()
        .expect("the host in DATABASE_URL has an address");

    let mut stream =
        TcpStream::connect_timeout(&socket, TIMEOUT).expect("Postgres accepts a connection");
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("a read timeout can be set");
    stream
        .write_all(&SSL_REQUEST)
        .expect("the SSL request is sent");
    let mut answer = [0];
    stream
        .read_exact(&mut answer)
        .expect("Postgres answers the SSL request");

    assert!(
        matches!(answer[0], b'S' | b'N'),
        "expected S or N from Postgres, got byte {}",
        answer[0]
    );
}
