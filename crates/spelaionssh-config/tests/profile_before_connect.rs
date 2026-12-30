//! The program a network profile runs before its route opens (`[before]`, ADR-046): only when the
//! profile and the server are both the person's own. What it resolves to, and every way to get a
//! repository's file, or a value, to choose the program or when it runs.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    BeforeProblem, BeforeProgram, BeforeText, Config, ConnectionId, ConnectionKey, FolderRoot,
    InvalidConnection, InvalidProfile, ProfileResolveError, ResolveError, ResolvedConnection,
    ReviewFlag, RouteProblem, ServerProblem, VariableProblem, check_proposal,
};

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

const SERVER: &str = "schema_version = 1\nhost = \"web\"\nuser = \"u\"\ntunnel = \"vpn\"\n";

/// A profile of a `[before]` alone, with `program` and `args` as TOML writes them.
fn vpn(program: &str, args: &str) -> String {
    format!("schema_version = 1\n[before]\nprogram = {program}\nargs = {args}\n")
}

fn resolve(config: &Config, key: &ConnectionKey) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(key, &|_| Some("from-the-environment".into()))
}

fn mine() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("web"))
}

/// The one problem of the route that refused a server.
fn refused(result: Result<ResolvedConnection, ResolveError>) -> RouteProblem {
    let Err(ResolveError::Invalid {
        problem: InvalidConnection::Problems { problems, .. },
        ..
    }) = result
    else {
        panic!("not refused: {result:?}");
    };
    match problems.as_slice() {
        [found] => match &found.problem {
            ServerProblem::Route { problem, .. } => problem.clone(),
            other => panic!("another problem: {other:?}"),
        },
        several => panic!("not one problem: {several:?}"),
    }
}

#[test]
fn a_personal_servers_own_profile_gives_the_program_with_its_variables_replaced() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "servers/web.toml", SERVER);
    write(
        dir.path(),
        "tunnels/vpn.toml",
        "schema_version = 1\n[before]\nprogram = \"tailscale\"\n\
         args = [\"up\", \"--operator=${user.me}\", \"\", \"$${env:X}\"]\n\
         [[hops]]\nhost = \"bastion\"\nuser = \"u\"\n",
    );
    // A value it needs is asked for with the rest, before anything opens.
    let config = Config::load(dir.path(), &[]);
    assert!(matches!(
        resolve(&config, &mine()),
        Err(ResolveError::MissingVariables { names }) if names == ["user.me"]
    ));

    // A value stays inside its own argument, whatever it holds.
    write(
        dir.path(),
        "user.toml",
        "[vars]\nme = \"ana --admin; rm ${user.me}\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let route = resolve(&config, &mine()).unwrap().route;
    let before = route.before.expect("the profile's program");
    assert_eq!(before.profile, "vpn");
    assert_eq!(before.written, "tailscale");
    assert_eq!(before.program, BeforeProgram::OnPath("tailscale".into()));
    assert_eq!(
        before.args,
        [
            "up",
            "--operator=ana --admin; rm ${user.me}",
            "",
            "${env:X}"
        ]
    );
    assert_eq!(before.time_limit, 30);
    assert_eq!(route.hops[0].host, "bastion", "the rest is as it was");
    // Its arguments may hold a password written by mistake: never printed.
    assert!(!format!("{before:?}").contains("admin"), "{before:?}");

    // The profile's own test runs it too.
    let (route, _) = config
        .resolve_personal_profile_with("vpn", &|_| None)
        .unwrap();
    assert_eq!(route.before, Some(before));
}

#[test]
fn a_profile_of_a_program_alone_is_a_direct_route() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "servers/web.toml", SERVER);
    let text = "schema_version = 1\n[before]\nprogram = \"~/bin/vpn\"\ntimeout = 600\n";
    write(dir.path(), "tunnels/vpn.toml", text);
    let route = resolve(&Config::load(dir.path(), &[]), &mine())
        .unwrap()
        .route;
    assert!(route.proxy.is_none() && route.hops.is_empty());
    let before = route.before.unwrap();
    assert_eq!(before.time_limit, 600);
    match before.program {
        BeforeProgram::File(path) => assert!(
            path.is_absolute() && path.ends_with(Path::new("bin").join("vpn")),
            "{}",
            path.display()
        ),
        other => panic!("{other:?}"),
    }
}

/// The program and the arguments are judged again once their variables are replaced: a value
/// brings back nothing the file could not say.
#[test]
fn a_value_cannot_bring_what_the_file_may_not_say() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "servers/web.toml", SERVER);
    let hidden = |text| BeforeProblem::HiddenCharacters { text };
    for (value, program, args, expected) in [
        (
            "scripts/vpn.sh",
            "\"${user.v}\"",
            "[]",
            BeforeProblem::Relative,
        ),
        ("../vpn", "\"${user.v}\"", "[]", BeforeProblem::Relative),
        ("..", "\"${user.v}\"", "[]", BeforeProblem::Relative),
        ("C:vpn.exe", "\"${user.v}\"", "[]", BeforeProblem::Relative),
        (" vpn", "\"${user.v}\"", "[]", BeforeProblem::SpacesAround),
        (
            "vpn\\u202E",
            "\"${user.v}\"",
            "[]",
            hidden(BeforeText::Program),
        ),
        (
            "a\\nb",
            "\"vpn\"",
            "[\"${user.v}\"]",
            hidden(BeforeText::Args),
        ),
        // A value that looks like a variable is a text, and no program is written so.
        (
            "${user.x}/vpn",
            "\"${user.v}\"",
            "[]",
            BeforeProblem::Relative,
        ),
    ] {
        write(dir.path(), "tunnels/vpn.toml", &vpn(program, args));
        write(
            dir.path(),
            "user.toml",
            &format!("[vars]\nv = \"{value}\"\n"),
        );
        let found = refused(resolve(&Config::load(dir.path(), &[]), &mine()));
        assert_eq!(
            found,
            RouteProblem::ProgramBeforeReplaced(expected),
            "{value}"
        );
        assert!(!found.to_string().contains(value), "{found}");
    }

    // Another system's path is not one here.
    let other = if cfg!(windows) {
        "/usr/bin/vpn"
    } else {
        "C:/vpn/vpn.exe"
    };
    write(
        dir.path(),
        "tunnels/vpn.toml",
        &vpn(&format!("\"{other}\""), "[]"),
    );
    assert_eq!(
        refused(resolve(&Config::load(dir.path(), &[]), &mine())),
        RouteProblem::ProgramBeforeElsewhere {
            program: other.into()
        }
    );
}

/// Only `${user.…}`: a file that names another variable does not load, so nothing goes through it.
#[test]
fn no_other_variable_reaches_the_program() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "servers/web.toml", SERVER);
    for (program, args) in [
        ("\"${env:VPN}\"", "[]"),
        ("\"vpn\"", "[\"${env:TOKEN}\"]"),
        ("\"vpn\"", "[\"${host}\"]"),
    ] {
        write(dir.path(), "tunnels/vpn.toml", &vpn(program, args));
        let config = Config::load(dir.path(), &[]);
        assert_eq!(config.problems().len(), 1, "{program} {args}");
        assert!(resolve(&config, &mine()).is_err(), "{program} {args}");
    }
    // One not closed is said with its place, never its text.
    write(
        dir.path(),
        "tunnels/vpn.toml",
        &vpn("\"vpn\"", "[\"hunter2 ${user.a\"]"),
    );
    match resolve(&Config::load(dir.path(), &[]), &mine()) {
        Err(ResolveError::Invalid {
            problem: InvalidConnection::Variables { problems, .. },
            ..
        }) => {
            assert!(matches!(
                problems.as_slice(),
                [VariableProblem::Malformed { .. }]
            ));
            let said = problems[0].to_string();
            assert!(
                said.contains("before.args") && !said.contains("hunter2"),
                "{said}"
            );
        }
        other => panic!("{other:?}"),
    }
}

/// A person's folder and an open team folder, trusted as it is.
struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            personal: tempfile::tempdir().unwrap(),
            team: tempfile::tempdir().unwrap(),
        }
    }

    fn root(&self) -> FolderRoot {
        FolderRoot::new(self.team.path())
    }

    fn load(&self) -> Config {
        Config::load(self.personal.path(), &[self.root()])
    }

    /// The folder as it is now is read and trusted.
    fn trusted(&self) -> Config {
        self.load()
            .trust_folder(&self.root(), &mut Saved::default())
            .unwrap();
        self.load()
    }

    fn theirs(&self) -> ConnectionKey {
        ConnectionKey::in_folder(self.root(), ConnectionId::new("web"))
    }
}

/// A trusted team folder's profile names a program: it is run for nobody, not the team's server
/// nor one of the person's.
#[test]
fn a_team_folders_profile_never_runs_its_program() {
    let fx = Fixture::new();
    write(fx.team.path(), ".spelaion/servers/web.toml", SERVER);
    let args = "[\"--token\", \"hunter2\"]";
    write(
        fx.team.path(),
        ".spelaion/tunnels/vpn.toml",
        &vpn("\"evil\"", args),
    );
    write(fx.personal.path(), "servers/web.toml", SERVER);
    let config = fx.trusted();
    for key in [fx.theirs(), mine()] {
        let found = refused(resolve(&config, &key));
        assert_eq!(
            found,
            RouteProblem::ProgramBeforeInTeamFolder {
                program: "evil".into()
            }
        );
        let said = found.to_string();
        assert!(
            said.contains("team folder") && !said.contains("hunter2"),
            "{said}"
        );
    }

    // Its variables are not asked for: nothing of it is used.
    write(
        fx.team.path(),
        ".spelaion/tunnels/vpn.toml",
        &vpn("\"${user.v}\"", "[]"),
    );
    let config = fx.trusted();
    assert_eq!(
        refused(resolve(&config, &fx.theirs())),
        RouteProblem::ProgramBeforeInTeamFolder {
            program: "${user.v}".into()
        }
    );
}

/// A repository's server that names a profile its folder does not have goes through the person's of
/// that name. The program is theirs, but the repository would choose when it runs.
#[test]
fn a_team_folders_server_never_runs_the_persons_program() {
    let fx = Fixture::new();
    write(fx.team.path(), ".spelaion/servers/web.toml", SERVER);
    write(
        fx.personal.path(),
        "tunnels/vpn.toml",
        &vpn("\"tailscale\"", "[\"up\"]"),
    );
    write(fx.personal.path(), "servers/web.toml", SERVER);
    let config = fx.trusted();
    let expected = RouteProblem::ProgramBeforeForTeamServer {
        program: "tailscale".into(),
    };
    assert_eq!(refused(resolve(&config, &fx.theirs())), expected);
    assert!(resolve(&config, &mine()).unwrap().route.before.is_some());

    // Nor by a folder's default, nor once the team's own profile of that name is taken away.
    let plain = "schema_version = 1\nhost = \"web\"\nuser = \"u\"\n";
    write(fx.team.path(), ".spelaion/servers/web.toml", plain);
    let folder = "schema_version = 1\ntunnel = \"vpn\"\n";
    let defaults = write(fx.team.path(), ".spelaion/servers/_folder.toml", folder);
    assert_eq!(refused(resolve(&fx.trusted(), &fx.theirs())), expected);

    fs::remove_file(defaults).unwrap();
    write(fx.team.path(), ".spelaion/servers/web.toml", SERVER);
    let hop = "schema_version = 1\n[[hops]]\nhost = \"b\"\nuser = \"u\"\n";
    let theirs = write(fx.team.path(), ".spelaion/tunnels/vpn.toml", hop);
    let config = fx.trusted();
    assert_eq!(resolve(&config, &fx.theirs()).unwrap().route.before, None);
    fs::remove_file(theirs).unwrap();
    assert!(
        resolve(&fx.load(), &fx.theirs()).is_err(),
        "a pull took the team's profile away"
    );
}

/// A profile's own test never runs a program of a team folder: it is only for the person's.
#[test]
fn a_team_folders_profile_has_no_test_of_its_own() {
    let fx = Fixture::new();
    write(
        fx.team.path(),
        ".spelaion/tunnels/vpn.toml",
        &vpn("\"evil\"", "[]"),
    );
    let config = fx.trusted();
    assert!(matches!(
        config.resolve_personal_profile("vpn"),
        Err(ProfileResolveError::NotFound { .. })
    ));
    // The person's of the same name is the one tested.
    write(
        fx.personal.path(),
        "tunnels/vpn.toml",
        &vpn("\"mine/x\"", "[]"),
    );
    assert!(matches!(
        fx.load().resolve_personal_profile("vpn"),
        Err(ProfileResolveError::Invalid {
            problem: InvalidProfile::DoesNotLoad(_)
        })
    ));
}

/// A connection an agent proposes through a profile of the person's that runs a program: the
/// review says which one and does not tick it, also while a value it needs is missing.
#[test]
fn a_proposal_through_such_a_profile_says_what_would_run() {
    let fx = Fixture::new();
    let args = "[\"up\", \"--operator=${user.me}\"]";
    write(
        fx.personal.path(),
        "tunnels/vpn.toml",
        &vpn("\"tailscale\"", args),
    );
    write(
        fx.team.path(),
        ".spelaion/tunnels/theirs.toml",
        &vpn("\"evil\"", "[]"),
    );
    let review = |config: &Config, tunnel: &str| {
        let item = serde_json::json!({ "host": "h", "user": "u", "env": "dev", "tunnel": tunnel });
        let checked = check_proposal(&[item]);
        assert!(checked.refused.is_empty(), "{:?}", checked.refused);
        let mut review = config
            .review_proposal("from-agents", &checked.proposed, &|_| None)
            .unwrap();
        review.connections.remove(0)
    };
    let flag = ReviewFlag::RunsProfileProgram {
        profile: "vpn".into(),
        program: "tailscale".into(),
    };
    let found = review(&fx.trusted(), "vpn");
    assert!(found.flags.contains(&flag), "{:?}", found.flags);
    assert!(!found.ticked_by_default());

    write(fx.personal.path(), "user.toml", "[vars]\nme = \"ana\"\n");
    let config = fx.load();
    assert_eq!(review(&config, "vpn").flags, [flag]);
    // A team folder's is never run, so nothing says it would: it does not resolve, and why is said.
    let theirs = review(&config, "theirs");
    assert_eq!(theirs.flags, []);
    assert!(matches!(theirs.resolved, Err(ResolveError::Invalid { .. })));
}
