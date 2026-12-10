//! End-to-end checks of `SITE HASH` against a filesystem storage backend.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use unftp_core::auth::DefaultUser;
use unftp_core::controlchan::{Reply, ReplyCode};
use unftp_core::site::{SiteCommandContext, SiteCommandHandler};
use unftp_sbe_fs::Filesystem;
use unftp_site_hash::{HashAlgorithm, HashCommandHandler};

const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const ABC_SHA1: &str = "a9993e364706816aba3e25717850c26c9cd0d89d";
const ABC_MD5: &str = "900150983cd24fb0d6963f7d28e17f72";
const ABC_CRC32: &str = "352441c2";

fn fixture_root() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let result = std::env::temp_dir().join(format!("unftp-site-hash-tests-{}", std::process::id()));
        std::fs::create_dir_all(&result).unwrap();
        std::fs::write(result.join("abc.txt"), b"abc").unwrap();
        std::fs::write(result.join("with space.txt"), b"abc").unwrap();
        result
    })
    .clone()
}

fn context(arguments: &str, user: Option<DefaultUser>) -> SiteCommandContext<Filesystem, DefaultUser> {
    let storage = Arc::new(Filesystem::new(fixture_root()).unwrap());
    let context = SiteCommandContext::new("HASH", arguments, storage);
    let context = if user.is_some() { context.with_username("anonymous") } else { context };
    context.with_user(user)
}

async fn run(arguments: &str) -> Reply {
    HashCommandHandler::default().handle(&context(arguments, Some(DefaultUser))).await
}

fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

#[tokio::test]
async fn hashes_with_each_named_algorithm_in_any_case() {
    let cases = [
        ("SHA-256", "SHA-256", ABC_SHA256),
        ("sha-256", "SHA-256", ABC_SHA256),
        ("SHA-1", "SHA-1", ABC_SHA1),
        ("sha1", "SHA-1", ABC_SHA1),
        ("MD5", "MD5", ABC_MD5),
        ("md5", "MD5", ABC_MD5),
        ("CRC32", "CRC32", ABC_CRC32),
        ("crc32", "CRC32", ABC_CRC32),
    ];
    for (name, canonical, digest) in cases {
        let reply = run(&format!("-a {name} /abc.txt")).await;
        let expected = Reply::new_multiline(ReplyCode::FileStatus, lines(&[&format!("{canonical} {digest} /abc.txt")]));
        assert_eq!(reply, expected, "algorithm {name}");
    }
}

#[tokio::test]
async fn uses_default_algorithm_when_none_is_named() {
    let reply = run("/abc.txt").await;
    let expected = Reply::new_multiline(ReplyCode::FileStatus, lines(&[&format!("SHA-256 {ABC_SHA256} /abc.txt")]));
    assert_eq!(reply, expected);
}

#[tokio::test]
async fn hashes_each_path_in_order_including_quoted_names() {
    let reply = run(r#"-a md5 /abc.txt "/with space.txt""#).await;
    let expected = Reply::new_multiline(
        ReplyCode::FileStatus,
        lines(&[&format!("MD5 {ABC_MD5} /abc.txt"), &format!("MD5 {ABC_MD5} /with space.txt")]),
    );
    assert_eq!(reply, expected);
}

#[tokio::test]
async fn reports_each_failed_path_on_its_own_line() {
    let reply = run("/abc.txt /does-not-exist.txt").await;
    match reply {
        Reply::MultiLine { code, lines } => {
            assert_eq!(code, ReplyCode::FileError);
            assert_eq!(lines.len(), 2);
            assert_eq!(lines[0].as_str(), format!("SHA-256 {ABC_SHA256} /abc.txt"));
            assert!(lines[1].as_str().starts_with("/does-not-exist.txt: "), "unexpected line: {}", lines[1]);
        }
        other => panic!("expected a multi-line reply, got {other:?}"),
    }
}

#[tokio::test]
async fn rejects_missing_paths() {
    let reply = run("-a md5").await;
    assert!(matches!(
        reply,
        Reply::CodeAndMsg {
            code: ReplyCode::ParameterSyntaxError,
            ..
        }
    ));
}

#[tokio::test]
async fn requires_authenticated_user() {
    let reply = HashCommandHandler::default().handle(&context("/abc.txt", None)).await;
    assert!(matches!(
        reply,
        Reply::CodeAndMsg {
            code: ReplyCode::NotLoggedIn,
            ..
        }
    ));
}

#[test]
fn help_describes_usage_and_default_algorithm() {
    let help = SiteCommandHandler::<Filesystem, DefaultUser>::help(&HashCommandHandler::new(HashAlgorithm::Md5));
    assert_eq!(help.summary(), "Show the hash of one or more files");
    assert_eq!(help.usage(), Some("[-a SHA-256|SHA-1|MD5|CRC32] [--] <path>..."));
    assert!(help.description().starts_with("Without -a, MD5 is used."), "{}", help.description());
    assert_eq!(help.description().lines().count(), 3);
}

/// Sends `command` after an anonymous login and returns every line of the reply.
async fn reply_over_ftp(command: &str) -> Vec<String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = libunftp::ServerBuilder::new(Box::new(|| Filesystem::new(fixture_root()).unwrap()))
        .site_command("HASH", HashCommandHandler::default())
        .build()
        .unwrap();
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let _ = server.service(stream).await;
    });

    let mut stream = BufReader::new(tokio::net::TcpStream::connect(addr).await.unwrap());
    let mut line = String::new();
    for (send, expected) in [(None, "220 "), (Some("USER anonymous\r\n"), "331 "), (Some("PASS anonymous\r\n"), "230 ")] {
        if let Some(send) = send {
            stream.get_mut().write_all(send.as_bytes()).await.unwrap();
        }
        line.clear();
        stream.read_line(&mut line).await.unwrap();
        assert!(line.starts_with(expected), "{line:?}");
    }

    stream.get_mut().write_all(command.as_bytes()).await.unwrap();
    let mut reply = Vec::new();
    loop {
        line.clear();
        assert!(stream.read_line(&mut line).await.unwrap() > 0, "connection closed: {reply:?}");
        reply.push(line.trim_end_matches("\r\n").to_string());
        if line.as_bytes().get(3) == Some(&b' ') && line.as_bytes()[..3].iter().all(u8::is_ascii_digit) {
            task.abort();
            return reply;
        }
    }
}

#[tokio::test]
async fn help_site_lists_and_describes_hash_over_ftp() {
    let listing = reply_over_ftp("HELP SITE\r\n").await;
    assert!(listing.contains(&" HASH  Show the hash of one or more files".to_string()), "{listing:?}");

    assert_eq!(
        reply_over_ftp("HELP SITE HASH\r\n").await,
        [
            "214-SITE HASH: Show the hash of one or more files",
            " Usage: SITE HASH [-a SHA-256|SHA-1|MD5|CRC32] [--] <path>...",
            " Without -a, SHA-256 is used. Algorithm names are case-insensitive.",
            " Quote paths containing spaces, and put -- before a path starting with -.",
            " At most 100 paths. Each reply line is <algorithm> <digest> <path>.",
            "214 End",
        ]
    );
}
