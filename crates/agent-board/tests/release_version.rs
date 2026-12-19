use assert_cmd::Command;
use std::{fs, path::Path};

#[test]
fn release_checker_selects_version_and_previous_tag() {
    for (requested, tags, expected) in [
        ("", "v0.3.10\nv0.3.9\nother\n", Some("0.3.11 v0.3.10\n")),
        ("", "v0.2.5\n", Some("0.2.6 v0.2.5\n")),
        ("0.2.4", "v0.2.3\n", Some("0.2.4 v0.2.3\n")),
        ("0.2.4", "v0.2.4\n", None),
        ("0.2.4", "v0.2.5\n", None),
        ("0.2.4", "", Some("0.2.4 \n")),
        ("", "", None),
        ("", "v0.2.18446744073709551615\n", None),
        ("", "v0.2.3-rc.1\n", None),
        ("", "v1.0\n", None),
        ("0.2.4\nignored", "", None),
        ("01.0.0", "", None),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_release-check"))
            .arg(requested)
            .write_stdin(tags)
            .assert();
        match expected {
            Some(value) => result.success().stdout(value),
            None => result.failure().stdout(""),
        };
    }
    let limit = 1 << 20;
    for (size, accepted) in [(limit, true), (limit + 1, false)] {
        // A benign non-version tag so the result depends only on the bound.
        let result = Command::new(env!("CARGO_BIN_EXE_release-check"))
            .arg("1.2.3")
            .write_stdin(vec![b'x'; size])
            .assert();
        assert_eq!(result.get_output().status.success(), accepted);
    }
}

#[test]
fn cargo_build_selects_release_tag_or_dev_version() {
    let fixture = tempfile::tempdir().unwrap();
    let outer = fixture.path();
    let workspace = outer.join("workspace");
    let crate_dir = workspace.join("crates/agent-board");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::create_dir_all(crate_dir.join("src")).unwrap();
    for path in ["build.rs", "src/release_version.rs"] {
        fs::copy(source.join(path), crate_dir.join(path)).unwrap();
    }
    fs::write(
        workspace.join("Cargo.toml"),
        "[workspace]\nmembers = ['crates/agent-board']\nresolver = '3'\n",
    )
    .unwrap();
    fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = 'version-test'\nversion = '1.2.3'\nedition = '2024'\n",
    )
    .unwrap();
    fs::write(
        crate_dir.join("src/main.rs"),
        r#"fn main() { println!("{}", env!("AGENT_BOARD_VERSION")); }"#,
    )
    .unwrap();

    let git = |dir: &Path, args: &[&str]| {
        Command::new("git")
            .current_dir(dir)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", outer)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=Version Test",
                "-c",
                "user.email=version@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "tag.gpgsign=false",
            ])
            .args(args)
            .assert()
            .success();
    };
    let run = |target, release: Option<&str>, expected| {
        let mut cargo = Command::new(env!("CARGO"));
        cargo
            .current_dir(&crate_dir)
            .args(["run", "--quiet", "--offline", "--target-dir"])
            .arg(outer.join(target));
        if let Some(version) = release {
            cargo.env("AGENT_BOARD_RELEASE_VERSION", version);
        } else {
            cargo.env_remove("AGENT_BOARD_RELEASE_VERSION");
        }
        cargo.assert().success().stdout(expected);
    };
    git(outer, &["init", "--template="]);
    git(outer, &["commit", "--allow-empty", "-m", "Enclosing repo"]);
    git(outer, &["tag", "v9.9.9"]);
    run("archive-target", None, "1.2.3-dev\n");

    let git = |args: &[&str]| git(&workspace, args);
    let run = |release, expected| run("checkout-target", release, expected);
    git(&["init", "--template="]);
    git(&["add", "."]);
    git(&["commit", "-m", "Fixture"]);
    git(&["tag", "v2.9.0-rc.1"]);
    run(None, "1.2.3-dev\n");
    git(&["tag", "-d", "v2.9.0-rc.1"]);
    git(&["tag", "v2.9.0"]);
    run(None, "2.9.0\n");
    run(Some("3.0.0"), "3.0.0\n");
    run(None, "2.9.0\n");
    git(&["commit", "--allow-empty", "-m", "Advance past the tag"]);
    run(None, "1.2.3-dev\n");
    git(&["checkout", "--detach", "v2.9.0"]);
    run(None, "2.9.0\n");
}
