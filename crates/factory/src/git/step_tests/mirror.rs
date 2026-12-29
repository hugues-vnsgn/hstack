use std::env;
use std::io::{Read, Write as _};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use crate::git::testing::*;
use crate::git::{Git, GitError, Mirror, args};
use crate::os::process::NULL_DEVICE;
use crate::os::testing::{another_hstack, set_mode, write_program};
use crate::text::redact::MASK;
use crate::types::{CommitId, ForgeToken, RepoPath};

#[test]
fn the_base_is_what_the_far_side_has_now() {
    let world = World::new();
    let tracked = git(&world.owner(), &["rev-parse", "origin/main"]);
    write(&world.owner(), "src/app.ts", "the owner's own change\n");
    let local = commit_all(&world.owner(), "not pushed");
    let newest = world.push_upstream("VERSION", "v2\n");
    let before = files_in(&world.owner());

    let (mirror, base) = world.fetch();

    assert_eq!(base, newest);
    assert_ne!([base.as_str(); 2], [&tracked, local.as_str()]);
    assert_eq!(
        mirror.path(),
        world.home.root().join("mirrors/demo-repo.git")
    );
    assert_eq!(
        git(mirror.path(), &["rev-parse", "--is-bare-repository"]),
        "true"
    );
    assert_eq!(mirror.origin_url().unwrap(), text(&world.origin()));
    let newer = world.push_upstream("VERSION", "v3\n");
    assert_eq!(world.fetch(), (mirror, newer));
    // Nothing of it touches the owner's checkout.
    assert_eq!(files_in(&world.owner()), before);
    assert_eq!(git(&world.owner(), &["rev-parse", "HEAD"]), local.as_str());
    assert_eq!(git(&world.owner(), &["rev-parse", "origin/main"]), tracked);
}

#[test]
fn an_origin_beside_the_checkout_becomes_absolute() {
    let world = World::new();
    let hub = Git::new(&world.toolchain());
    let set = |url: &str| git(&world.owner(), &["config", "remote.origin.url", url]);
    for (url, shown) in [
        ("../origin.git", text(&world.origin())),
        (
            "git@github.com:acme/widgets.git",
            "git@github.com:acme/widgets.git",
        ),
        (
            "https://github.com/acme/w.git",
            "https://github.com/acme/w.git",
        ),
    ] {
        set(url);
        assert_eq!(hub.origin_url(&world.owner()).unwrap(), shown);
    }
    set("--upload-pack=x");
    let refused = hub.origin_url(&world.owner()).unwrap_err();
    assert!(matches!(refused, GitError::Refused(_)), "{refused}");
    let refused = hub.origin_url(&world.toolchain()).unwrap_err();
    assert!(refused.to_string().ends_with("has no remote.origin.url"));
}

#[test]
fn something_else_with_the_name_of_the_mirror_stays() {
    let world = World::new();
    let path = world.home.mirror(&world.repo.repo_id);
    write(&path, "README", "not a repository\n");
    let refused = world.try_fetch("main").unwrap_err();
    assert!(
        refused
            .to_string()
            .ends_with("exists but is not a bare git repository")
    );
    assert_eq!(names_in(&path), ["README"]);
    // A checkout has its `.git` in it.
    std::fs::remove_dir_all(&path).unwrap();
    git(
        &world.root,
        &["clone", "-q", text(&world.origin()), text(&path)],
    );
    world.try_fetch("main").unwrap_err();
}

#[test]
fn a_name_that_is_no_branch_is_refused_before_anything_is_made() {
    let world = World::new();
    for name in [
        "-upload-pack=x",
        "bad..name",
        "bad name",
        "",
        " ",
        "a\nb",
        "a.lock",
    ] {
        let refused = world.try_fetch(name).unwrap_err();
        assert!(
            matches!(&refused, GitError::Branch(bad) if bad == name),
            "{refused}"
        );
    }
    assert!(!world.home.root().exists());
    let missing = world.try_fetch("no-such-branch").unwrap_err();
    assert!(
        matches!(missing, GitError::Failed { code: 128, .. }),
        "{missing}"
    );
}

#[test]
fn a_mirror_that_another_program_made_first_stays() {
    let world = World::new();
    let (mirror, _) = world.fetch();
    let first = world.root.join("made-by-another");
    std::fs::rename(mirror.path(), &first).unwrap();
    git(
        &first,
        &["update-ref", "refs/heads/first", "refs/remotes/origin/main"],
    );
    // It gets its name after this program has looked for it.
    world.fake_git(&format!(
        "case \" $* \" in *' init '*) mv '{}' '{}';; esac",
        text(&first),
        text(mirror.path())
    ));
    assert_eq!(Mirror::ensure(&world.home, &world.repo).unwrap(), mirror);
    assert!(!first.exists() && mirror.branch("first").is_ok());
    assert_eq!(
        names_in(&world.home.root().join("mirrors")),
        ["demo-repo.git"]
    );
}

#[test]
fn a_mirror_that_cannot_be_made_leaves_no_part() {
    let world = World::new();
    world.fake_git("case \" $* \" in *' config gc.auto '*) exit 3;; esac");
    let failed = world.try_fetch("main").unwrap_err();
    assert!(
        matches!(failed, GitError::Failed { code: 3, .. }),
        "{failed}"
    );
    assert_eq!(names_in(&world.home.root().join("mirrors")), [""; 0]);
}

#[test]
fn a_branch_moves_on_both_sides() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let remote = world.remote();
    assert_eq!(mirror.remote_branch(BRANCH, &remote).unwrap(), None);
    write(&path, "src/app.ts", "export const a = 2;\n");
    let head = clone_of(&mirror, &path)
        .commit(&base, "feat: a")
        .unwrap()
        .unwrap();
    assert_eq!(mirror.branch(BRANCH).unwrap(), head);
    mirror.push(&head, BRANCH, &remote).unwrap();
    assert_eq!(
        mirror.remote_branch(BRANCH, &remote).unwrap(),
        Some(head.clone())
    );
    // The same push again changes nothing.
    mirror.push(&head, BRANCH, &remote).unwrap();
    // A branch whose name only ends the same is another one.
    git(
        &world.origin(),
        &[
            "update-ref",
            &format!("refs/heads/a/refs/heads/{BRANCH}"),
            base.as_str(),
        ],
    );
    assert_eq!(mirror.remote_branch(BRANCH, &remote).unwrap(), Some(head));

    mirror.set_branch(BRANCH, Some(&base)).unwrap();
    assert_eq!(mirror.branch(BRANCH).unwrap(), base);
    for _ in 0..2 {
        mirror.set_branch(BRANCH, None).unwrap();
        assert!(mirror.branch(BRANCH).is_err());
    }
}

#[test]
fn a_mirror_knows_its_commits() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    assert!(mirror.has_commit(&base).unwrap());
    let tree = git(mirror.path(), &["rev-parse", &format!("{base}^{{tree}}")]);
    for other in [tree, "1".repeat(40)] {
        assert!(!mirror.has_commit(&other.parse().unwrap()).unwrap());
    }
    write(&world.upstream(), "src/old.ts", b"one\r\ntwo\xff\n");
    let head = commit_all(&world.upstream(), "first\n\nSaid: this");
    world.publish_upstream();
    world.fetch();
    let diff = mirror.diff(&base, &head).unwrap();
    assert!(diff.ends_with("+one\n+two\u{fffd}\n"), "{diff}");
    assert_eq!(
        mirror.commit_messages(&base, &head).unwrap(),
        "first\n\nSaid: this\n\n"
    );
    let changed = mirror.changed_files(&base, &head).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(
        (changed[0].status.as_str(), changed[0].new_path.as_ref()),
        ("M", None)
    );
}

// The login.

/// Everything in a folder that holds this text, and the names of the files too.
fn holds(folder: &std::path::Path, text: &str) -> Vec<std::path::PathBuf> {
    let found = files_in(folder).into_iter().filter(|(path, (_, content))| {
        let name = path.to_string_lossy();
        name.contains(text) || String::from_utf8_lossy(content).contains(text)
    });
    found.map(|(path, _)| path).collect()
}

#[test]
fn the_token_stands_only_in_the_variables_of_git() {
    let world = World::new();
    world.record_calls();
    let (mirror, base) = world.fetch();
    let remote = world.remote();
    mirror.push(&base, BRANCH, &remote).unwrap();
    mirror.remote_branch(BRANCH, &remote).unwrap();
    let calls = world.take_calls();
    let with_token: Vec<_> = calls
        .iter()
        .filter(|call| call.env.contains_key("GH_TOKEN"))
        .collect();
    assert_eq!(with_token.len(), 3);
    for call in &calls {
        assert!(
            !call.args.iter().any(|word| word.contains(TOKEN)),
            "{call:?}"
        );
    }
    for call in with_token {
        assert_eq!(call.env["GH_TOKEN"], TOKEN);
    }
    assert_eq!(
        holds(&world.root, TOKEN),
        [""; 0].map(std::path::PathBuf::from)
    );
    write(&world.root, "control", format!("a {TOKEN} b"));
    assert_eq!(holds(&world.root, TOKEN).len(), 1);
}

#[test]
fn git_gets_the_token_as_it_is_and_only_for_github_over_https() {
    let world = World::new();
    let hub = Git::new(&world.toolchain());
    let ask = |token: &str, protocol: &str, host: &str| {
        let token = ForgeToken::new(token.to_owned()).unwrap();
        let question = format!("protocol={protocol}\nhost={host}\n\n");
        let login = hub.call().login(&token).stdin(question.as_bytes());
        login.run(args!["credential", "fill"]).unwrap()
    };
    for token in [
        r"a\nb",
        "-n",
        r"a\c tail",
        "%s%d",
        "-e x",
        "$(id)",
        "a'b\"c",
        TOKEN,
    ] {
        let expected =
            format!("protocol=https\nhost=github.com\nusername=x-access-token\npassword={token}\n");
        assert_eq!(ask(token, "https", "github.com").text(), expected);
    }
    for (protocol, host) in [
        ("https", "evil.example"),
        ("https", "github.com.evil.example"),
        ("https", "gist.github.com"),
        ("https", "github.com:8443"),
        ("http", "github.com"),
    ] {
        let answer = ask(TOKEN, protocol, host);
        assert_ne!(answer.code, 0, "{protocol} {host}");
        let said = [answer.stdout, answer.stderr].concat();
        assert!(!String::from_utf8_lossy(&said).contains(TOKEN));
    }
}

/// A web server on this computer that asks for a login each time. Gives its address, and each
/// request that it gets.
fn asks_for_login() -> (String, Receiver<String>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/acme/widgets.git", server.local_addr().unwrap());
    let (note, seen) = channel();
    thread::spawn(move || {
        for connection in server.incoming() {
            let mut connection = connection.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                match connection.read(&mut chunk) {
                    Ok(count) if count > 0 => request.extend_from_slice(&chunk[..count]),
                    _ => break,
                }
            }
            let answer = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"probe\"\r\n\
                          Content-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = connection.write_all(answer.as_bytes());
            if note
                .send(String::from_utf8_lossy(&request).into_owned())
                .is_err()
            {
                return;
            }
        }
    });
    (url, seen)
}

fn logins(seen: &Receiver<String>) -> (usize, usize) {
    let requests: Vec<String> = seen.try_iter().collect();
    let is_login = |request: &&String| request.to_lowercase().contains("\r\nauthorization:");
    (requests.len(), requests.iter().filter(is_login).count())
}

#[test]
fn no_other_host_gets_a_login() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    let (url, seen) = asks_for_login();
    let far = remote(&url);
    for refused in [
        Mirror::fetch_base(&world.home, &world.repo, "main", &far).map(drop),
        mirror.remote_branch(BRANCH, &far).map(drop),
        mirror.push(&base, BRANCH, &far),
    ] {
        let refused = refused.unwrap_err();
        assert!(!refused.to_string().contains(TOKEN), "{refused}");
    }
    let (requests, with_login) = logins(&seen);
    assert!(requests >= 3);
    assert_eq!(with_login, 0);

    // Git does send a login that it has for the host.
    let helper = "credential.helper=!f() { echo username=a; echo password=b; }; f";
    plain_git(&world.root, &["-c", helper, "ls-remote", &url]);
    let (_, with_login) = logins(&seen);
    assert!(with_login > 0);
}

/// Fetches from the address that another test names, with the variables that it sets.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn fetches_with_other_variables() {
    let (Ok(root), Ok(url)) = (env::var("HSTACK_TEST_ROOT"), env::var("HSTACK_TEST_URL")) else {
        return;
    };
    let world = World::at(root.into());
    let done = Mirror::fetch_base(&world.home, &world.repo, "main", &remote(&url));
    assert_eq!(done.is_ok(), !url.starts_with("http:"));
}

#[test]
fn git_gets_none_of_the_owners_variables_and_no_login_of_his() {
    let world = World::new();
    let owner_home = world.root.join("owner-home");
    let login = "machine 127.0.0.1 login a password of-the-owner\n";
    write(&owner_home, ".netrc", login);
    set_mode(&owner_home.join(".netrc"), 0o600);
    write(&owner_home, ".gitconfig", "[alias]\n\tx = y\n");
    world.record_calls();
    let elsewhere = world.root.join("elsewhere.git");
    let (web, seen) = asks_for_login();
    let origin = world.origin();
    for url in [text(&origin), &web] {
        let done = another_hstack(module_path!(), "fetches_with_other_variables")
            .env("HSTACK_TEST_ROOT", &world.root)
            .env("HSTACK_TEST_URL", url)
            .env("HOME", &owner_home)
            .env("GIT_DIR", &elsewhere)
            .env("GIT_TRACE", "1")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.bare")
            .env("GIT_CONFIG_VALUE_0", "nonsense")
            .env("GH_TOKEN", "of the owner")
            .env("LC_ALL", "C")
            .status()
            .unwrap();
        assert!(done.success(), "{url}");
    }
    let calls = world.take_calls();
    assert!(calls.len() > 10);
    let known = [
        "GH_TOKEN",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_NOSYSTEM",
        "GIT_TERMINAL_PROMPT",
        "HOME",
        "LANG",
        "LC_ALL",
        "LOGNAME",
        "PATH",
        "TMPDIR",
        "USER",
    ];
    for call in &calls {
        assert!(
            call.env.keys().all(|name| known.contains(&name.as_str())),
            "{call:?}"
        );
        assert_eq!(call.env["HOME"], NULL_DEVICE);
        assert_eq!(call.env["LC_ALL"], "C");
        assert!(call.env.get("GH_TOKEN").is_none_or(|token| token == TOKEN));
    }
    let (requests, with_login) = logins(&seen);
    assert!(requests > 0);
    assert_eq!(with_login, 0);

    // The owner's own Git does use that login.
    plain_git(&owner_home, &["ls-remote", &web]);
    assert!(logins(&seen).1 > 0);
}

// Errors.

/// Whether a text shows 8 characters of a secret in a row.
fn shows_part(text: &str, secret: &str) -> bool {
    let secret: Vec<char> = secret.chars().collect();
    secret
        .windows(8)
        .any(|part| text.contains(&part.iter().collect::<String>()))
}

#[test]
fn an_error_shows_no_part_of_a_secret() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    let remote = world.remote();
    let pattern = ["ghp_", "Cut0123456789abcdefABCDEF0123456789"].concat();
    for (secret, printed) in [(TOKEN, "$GH_TOKEN"), (&pattern, &pattern)] {
        // An error shows the last 2000 characters. These lengths cut the secret at each place.
        for after in [0, 10, 1960, 1975, 1985, 1990, 1995, 2000] {
            world.fake_git(&format!(
                "case \" $* \" in *' --porcelain '* | *' --heads '* | *' +refs/heads/main:'*)\n\
                 fill() {{ printf \"%$1s\" '' | tr ' ' \"$2\"; }}\n\
                 echo \"$(fill 3000 x) {printed} $(fill {after} y)\" >&2; exit 1;; esac"
            ));
            for failed in [
                world.try_fetch("main").map(drop),
                mirror.remote_branch(BRANCH, &remote).map(drop),
                mirror.push(&base, BRANCH, &remote),
            ] {
                let shown = failed.unwrap_err().to_string();
                assert!(!shows_part(&shown, secret), "{after}: {shown}");
                assert!(shown.contains(MASK) || after >= 1990, "{after}: {shown}");
                assert!(shown.contains("failed with exit 1: "), "{shown}");
            }
        }
    }
    assert!(shows_part(&format!("a{}", &TOKEN[5..15]), TOKEN));
}

#[test]
fn a_secret_in_an_address_or_an_answer_shows_in_no_error() {
    let world = World::new();
    let secret = ["ghp_", "Url0123456789abcdefABCDEF0123456789"].concat();
    let url = format!("https://x-access-token:{secret}@github.com/acme/widgets.git");
    git(&world.owner(), &["config", "remote.origin.url", &url]);
    world.fake_git("case \" $* \" in *' config remote.origin.url '*) exit 3;; esac");
    let shown = world.try_fetch("main").unwrap_err().to_string();
    assert!(shown.contains(" config remote.origin.url "), "{shown}");
    assert!(!shows_part(&shown, &secret), "{shown}");

    git(
        &world.owner(),
        &["config", "remote.origin.url", text(&world.origin())],
    );
    world.fake_git("");
    let (mirror, _) = world.fetch();
    for answer in [
        "$GH_TOKEN",
        "$GH_TOKEN\\trefs/heads/hstack/run-1",
        "a\\tb\\t$GH_TOKEN",
    ] {
        world.fake_git(&format!(
            "case \" $* \" in *' ls-remote '*) printf \"{answer}\\n\"; exit 0;; esac"
        ));
        let shown = mirror
            .remote_branch(BRANCH, &world.remote())
            .unwrap_err()
            .to_string();
        assert!(!shows_part(&shown, TOKEN), "{shown}");
        assert!(shown.contains(MASK), "{shown}");
    }
}

// How a push ends.

/// A clone's commit that no branch of the far side has.
fn commit_to_push(world: &World) -> (Mirror, CommitId, CommitId) {
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    write(&path, "src/app.ts", "export const a = 2;\n");
    let head = clone_of(&mirror, &path)
        .commit(&base, "feat: a")
        .unwrap()
        .unwrap();
    (mirror, base, head)
}

#[test]
fn a_push_that_the_far_side_refuses_has_failed() {
    let world = World::new();
    let (mirror, base, head) = commit_to_push(&world);
    let remote = world.remote();
    let other = world.push_upstream("VERSION", "v2\n");
    git(
        &world.origin(),
        &["update-ref", "refs/heads/hstack/run-1", other.as_str()],
    );
    let refused = mirror.push(&head, BRANCH, &remote).unwrap_err();
    assert!(
        matches!(refused, GitError::Failed { code: 1, .. }),
        "{refused}"
    );
    assert_eq!(mirror.remote_branch(BRANCH, &remote).unwrap(), Some(other));

    git(
        &world.origin(),
        &["update-ref", "-d", "refs/heads/hstack/run-1"],
    );
    let hook = world.origin().join("hooks/pre-receive");
    write_program(&hook, &shell("echo no >&2; exit 1\n"));
    let refused = mirror.push(&base, BRANCH, &remote).unwrap_err();
    assert!(
        matches!(refused, GitError::Failed { code: 1, .. }),
        "{refused}"
    );
    assert_eq!(mirror.remote_branch(BRANCH, &remote).unwrap(), None);
}

#[test]
fn a_push_without_an_answer_is_no_failed_push() {
    let world = World::new();
    let (mirror, _, head) = commit_to_push(&world);
    let remote = world.remote();
    let push = |script: &str, seconds| {
        world.fake_git(&format!("case \" $* \" in *' push '*) {script};; esac"));
        mirror
            .push_within(Duration::from_secs(seconds), &head, BRANCH, &remote)
            .unwrap_err()
    };
    let refs = format!("refs/heads/{BRANCH}");
    for script in [
        // What Git says when a web server takes the commit and then hangs up.
        "echo Done; echo 'send-pack: unexpected disconnect while reading sideband packet' >&2; \
         echo 'fatal: the remote end hung up unexpectedly' >&2; exit 1"
            .to_owned(),
        format!("printf '!\\t{head}:{refs}\\t[remote failure] (no report)\\n'; exit 1"),
        "echo '[rejected]'; echo '!\t[rejected]' >&2; exit 1".to_owned(),
    ] {
        let unknown = push(&script, 60);
        let GitError::PushUnknown(cause) = &unknown else {
            panic!("{unknown:?}");
        };
        assert!(matches!(**cause, GitError::Failed { code: 1, .. }));
        assert_eq!(unknown.to_string(), cause.to_string());
    }
    let unknown = push("sleep 60", 1);
    let GitError::PushUnknown(cause) = &unknown else {
        panic!("{unknown:?}");
    };
    assert!(matches!(**cause, GitError::TimedOut { seconds: 1, .. }));

    // The commit arrives and the answer does not. The far side tells it.
    let real = system_program("git");
    let lost = format!("'{}' \"$@\" > {NULL_DEVICE} 2>&1; exit 1", real.display());
    assert!(matches!(push(&lost, 60), GitError::PushUnknown(_)));
    world.fake_git("");
    assert_eq!(mirror.remote_branch(BRANCH, &remote).unwrap(), Some(head));
}

#[test]
fn a_change_names_renamed_files_and_gives_what_they_held() {
    let world = World::new();
    let body = "a line\n".repeat(20);
    let base = world.push_upstream("web/package.json", &body);
    git(&world.owner(), &["pull", "-q", "origin", "main"]);
    git(
        &world.owner(),
        &["mv", "web/package.json", "web/other.json"],
    );
    let head = commit_all(&world.owner(), "rename");
    let (mirror, _) = world.fetch();

    let changes = mirror.changes(&base, &head).unwrap();

    let renamed = changes.iter().find(|change| change.status == "R100");
    let change = renamed.expect("Git finds the renamed file");
    let [old, new] = ["web/package.json", "web/other.json"].map(RepoPath::new);
    assert!(change.touched().eq([&old, &new]));
    assert_eq!(mirror.file(&base, &old).unwrap(), Some(body.into_bytes()));
    assert_eq!(mirror.file(&head, &old).unwrap(), None);
    assert_eq!(mirror.file(&head, &RepoPath::new(*b"\xff")).unwrap(), None);
    assert!(mirror.changes(&base, &base).unwrap().is_empty());
}

#[test]
fn the_files_of_a_commit_are_those_below_its_top_and_no_others() {
    let world = World::new();
    let (_, before) = world.fetch();
    write(&world.upstream(), "docs/a file\nwith \u{fc}.md", "text\n");
    std::fs::remove_file(world.upstream().join("src/old.ts")).unwrap();
    commit_all(&world.upstream(), "another");
    world.publish_upstream();
    let (mirror, after) = world.fetch();
    let files = |commit: &CommitId| -> Vec<String> {
        let files = mirror.files(commit).unwrap();
        files
            .iter()
            .map(|path| path.to_text().into_owned())
            .collect()
    };

    let shared = [
        ".gitignore",
        "VERSION",
        "package-lock.json",
        "src/app.ts",
        "stack/package-lock.json",
        "stack/package.json",
    ];
    let with = |file: &str| {
        let mut files = shared.map(str::to_owned).to_vec();
        files.push(file.to_owned());
        files.sort();
        files
    };
    assert_eq!(files(&before), with("src/old.ts"));
    assert_eq!(files(&after), with("docs/a file\nwith \u{fc}.md"));
    let unknown = "e".repeat(40).parse().unwrap();
    mirror.files(&unknown).unwrap_err();
}
