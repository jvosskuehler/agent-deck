//! `deck-server`: Gegenstück des Decks auf einem Linux-Server (`deck_hooks::server`).

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    use deck_core::remote::accounts::{ENV_PAGES, LoginSpec};
    use deck_core::remote::launch::{GitCall, ServerSpec, decode};
    use deck_hooks::server::{Dirs, boot, chats, feed, git, laptop, login, moving, paste, repos, run, session, sync, workers};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    let Some(dirs) = Dirs::from_env() else {
        eprintln!("Agent Deck: REMOTE_HOME_MISSING");
        return 1.into();
    };
    let code = match arg(0) {
        "attach" => match decode::<ServerSpec>(arg(1)) {
            Some(spec) => session::attach(&dirs, &spec),
            None => 2,
        },
        "run" => run::run(&dirs, arg(1)),
        "feed" => {
            feed::feed(&dirs, std::io::BufReader::new(std::io::stdin()), &mut std::io::stdout());
            0
        }
        "boot" => {
            boot::boot(&dirs);
            0
        }
        "login" => decode::<LoginSpec>(arg(1)).map_or(2, |spec| login::login(&dirs, &spec, &mut std::io::stdin().lock())),
        "login-pages" => login::pages(&dirs, arg(1)),
        url if url.starts_with("https://") && std::env::var_os(ENV_PAGES).is_some() => login::note_page(url),
        "git" => decode::<GitCall>(arg(1)).map_or(2, |call| git::git(&dirs, &call)),
        "worker" => workers::main(&dirs, &args[1..]),
        "paste" => paste::paste(&dirs, arg(1), std::io::stdin()),
        "known" => moving::known(std::io::stdin()),
        "receive" => moving::receive(&dirs),
        "sync-look" => sync::look(&dirs, std::io::stdin()),
        "sync-put" => sync::put(&dirs),
        "sync-plugins" => sync::plugins(&dirs, std::io::stdin()),
        "repos" => repos::refresh(&dirs, std::io::stdin()),
        "laptop" => laptop::main(&dirs, &args[1..]),
        "chat" => chats::main(&dirs, &args[1..]),
        "bring" => laptop::bring(&dirs, arg(1)),
        _ => {
            eprintln!("deck-server attach|run|feed|login|login-pages|boot|git|known|receive|paste|worker|laptop|chat|bring|repos|sync-look|sync-put|sync-plugins");
            2
        }
    };
    std::process::ExitCode::from(u8::try_from(code).unwrap_or(1))
}

#[cfg(not(unix))]
fn main() {
    eprintln!("deck-server läuft nur unter Linux.");
}
