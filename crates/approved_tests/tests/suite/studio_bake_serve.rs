//! The lines that kjk Studio and a bake that stays open for its area (`kjk
//! detail-bake --serve`) send each other (`studio_core::bake_serve`). No
//! installs, and no bake runs.

use std::path::PathBuf;

use studio_core::bake_serve::{Answer, Request, RequestLevels, TAG};

/// A request to bake, with its levels.
fn bake(lights: &str, out: &str, levels: RequestLevels) -> Request {
    Request::Bake {
        lights: PathBuf::from(lights),
        out: PathBuf::from(out),
        levels,
    }
}

/// Each request and each answer reads back as it was written, and the
/// lines that neither side writes are refused. A request whose path is
/// empty, holds a tab or a line break, or is not UTF-8 is refused before it
/// is sent. A request line with an empty path, an unknown kind of levels or
/// a missing path is refused when it is read. An answer is only one that
/// `Answer::line` writes: `ready` alone, `baked` with a finite number of
/// seconds of 0 or more, and `failed` with its reason. Any other line that
/// starts with the tag gives a reason that names it, and a line of the
/// bake's log is no answer. No installs.
#[test]
fn bake_serve_round_trip() {
    approved_tests::init_stage_plugins();

    // Every kind of request reads back as it was written, paths with spaces
    // included.
    for request in [
        bake("/a b/lights.txt", "/out", RequestLevels::FromOptions),
        bake(
            "/a b/lights.txt",
            "/out",
            RequestLevels::File(PathBuf::from("/levels.txt")),
        ),
        bake(
            "/a b/lights.txt",
            "/o u t",
            RequestLevels::WorkOutInto(PathBuf::from("/levels out.txt")),
        ),
        Request::Quit,
    ] {
        let line = request.line().expect("the request has a line");
        assert!(line.ends_with('\n'), "{line:?}");
        assert_eq!(Request::parse(&line), Ok(request.clone()), "{line:?}");
        let crlf = line.replace('\n', "\r\n");
        assert_eq!(Request::parse(&crlf), Ok(request), "{crlf:?}");
    }

    // A path that cannot be a word of a line is refused before it is sent.
    for path in ["", "/a\tb", "/a\nb", "/a\rb"] {
        for request in [
            bake(path, "/out", RequestLevels::FromOptions),
            bake("/lights.txt", path, RequestLevels::FromOptions),
            bake(
                "/lights.txt",
                "/out",
                RequestLevels::File(PathBuf::from(path)),
            ),
            bake(
                "/lights.txt",
                "/out",
                RequestLevels::WorkOutInto(PathBuf::from(path)),
            ),
        ] {
            assert!(request.line().is_err(), "{path:?} was let through");
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let not_utf8 = std::ffi::OsStr::from_bytes(b"/lights\xff.txt");
        let request = Request::Bake {
            lights: PathBuf::from(not_utf8),
            out: PathBuf::from("/out"),
            levels: RequestLevels::FromOptions,
        };
        let why = request.line().expect_err("a path that is not UTF-8");
        assert!(why.contains("UTF-8"), "{why}");
    }

    // A request line that `Request::line` does not write is refused.
    for line in [
        "bake\t\t/out\toptions\n",
        "bake\t/lights.txt\t\toptions\n",
        "bake\t/lights.txt\t/out\tfile\t\n",
        "bake\t/lights.txt\t/out\tfile\n",
        "bake\t/lights.txt\t/out\toptions\t/levels.txt\n",
        "bake\t/lights.txt\t/out\tsome\t/levels.txt\n",
        "bake\t/lights.txt\t/out\n",
        "quit\tnow\n",
        "a line of the log\n",
        "\n",
    ] {
        assert!(Request::parse(line).is_err(), "{line:?} was read");
    }

    // Every answer reads back as it was written.
    for answer in [
        Answer::Ready,
        Answer::Baked(0.0),
        Answer::Baked(1.5),
        Answer::Failed("no card".into()),
    ] {
        assert_eq!(Answer::parse(&answer.line()), Some(Ok(answer)));
    }
    // A reason's tabs and line breaks become spaces, so it stays one line.
    let failed = Answer::Failed("lost\tthe\ncard\r".into()).line();
    assert_eq!(failed.matches('\n').count(), 1, "{failed:?}");
    assert_eq!(
        Answer::parse(&failed),
        Some(Ok(Answer::Failed("lost the card ".into())))
    );

    // A line of the bake's log is no answer, even one that starts with the
    // tag's text.
    for line in [
        "a line of the log".to_string(),
        String::new(),
        TAG.to_string(),
        format!("{TAG}-more\tready"),
        format!(" {TAG}\tready"),
    ] {
        assert_eq!(Answer::parse(&line), None, "{line:?}");
    }

    // A tagged line that `Answer::line` does not write gives a reason that
    // names it.
    for (line, named) in [
        (format!("{TAG}\tbaked\tNaN"), "NaN"),
        (format!("{TAG}\tbaked\tinf"), "inf"),
        (format!("{TAG}\tbaked\t-1.000"), "-1.000"),
        (format!("{TAG}\tbaked\tsoon"), "soon"),
        (format!("{TAG}\tbaked"), "baked"),
        (format!("{TAG}\tready\tnow"), "ready"),
        (format!("{TAG}\tfailed"), "failed"),
        (format!("{TAG}\tdone\t1.0"), "done"),
        (format!("{TAG}\t"), ""),
    ] {
        match Answer::parse(&line) {
            Some(Err(why)) => assert!(why.contains(named), "{line:?}: {why}"),
            other => panic!("{line:?} gave {other:?}"),
        }
    }
}
