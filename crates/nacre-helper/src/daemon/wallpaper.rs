//! One inotify reader, preserving each legacy engine's debounced JSON lines.
use super::{client, hub::Shared};
use crate::{json, paths::Paths, Result};
use nacre_protocol::{
    framing, wallpaper::WallpaperWatch, Id, Message, Mirror, Update, MAX_SAFE_INTEGER,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell, collections::BTreeMap, io::Write, os::unix::ffi::OsStrExt, path::Path, rc::Rc,
    time::Duration,
};

pub const TOPIC: &str = "wallpaper.watch";
pub type Generations = Rc<RefCell<BTreeMap<String, u64>>>;

// Raw paths intentionally retain symlink identity: changing an alias must not
// be mistaken for changing its target. Length prefixes delimit arbitrary Unix
// path bytes, and the private topic contains no personal path strings.
fn source(paths: &Paths, root: &Path, scheme: &Path, engine: &Path) -> Result<String> {
    let cwd = std::env::current_dir()?;
    let mut digest = Sha256::new();
    for path in [root, scheme, &paths.config, engine] {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        };
        let bytes = absolute.as_os_str().as_bytes();
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    Ok(format!("{:x}", digest.finalize()))
}

pub fn publish(
    hub: &Shared,
    generations: &Generations,
    available: bool,
    error: Option<&str>,
) -> Result<()> {
    let state = WallpaperWatch {
        available,
        generations: generations.borrow().clone(),
        error: error.map(str::to_owned),
    };
    state.validate()?;
    hub.borrow_mut()
        .publish(TOPIC, serde_json::to_value(state)?)?;
    Ok(())
}

/// A fresh install has no wallpaper: select the first bundled one through the normal selection.
/// Nothing happens once any wallpaper has been presented, so a user's choice is never overwritten.
async fn first_wallpaper(paths: &Paths, assets: &Path, engine: &Path) {
    // Setup seeds presentation.json and a last.txt naming the bundled demo; an applied wallpaper (the user's or
    // this one) leaves media.json, and an older install's last.txt names its own image.
    let state = paths.state.join("wallpaper");
    // A record naming a bundled demo that is gone (Forest left the packages) is no choice either: the first row is
    // applied instead of a grey desktop. A missing file of the user's own stays their choice.
    let gone_demo = |path: &str| path.contains("/demo-wallpapers/") && !Path::new(path).exists();
    let media = state.join("media.json");
    let applied = if media.exists() {
        !std::fs::read(&media)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|record| record["path"].as_str().is_some_and(gone_demo))
    } else {
        std::fs::read_to_string(state.join("last.txt"))
            .is_ok_and(|text| !text.trim().is_empty() && !text.contains("/demo-wallpapers/"))
    };
    if applied {
        return;
    }
    let Ok(rows) = crate::demo_wallpapers::ensure(paths, &assets.join("demo-wallpapers"), true)
    else {
        return;
    };
    if let Some(first) = rows.get(0).and_then(|row| row["path"].as_str()) {
        // The `wallpapers` setup module copies the demos into the library as nacre-<name>: prefer that copy, so
        // Strand lists the active wallpaper once.
        let library = Path::new(first).file_name().map(|name| {
            paths
                .home
                .join("Pictures/Wallpapers")
                .join(format!("nacre-{}", name.to_string_lossy()))
        });
        let chosen = library.filter(|path| path.is_file()).map_or_else(
            || first.to_owned(),
            |path| path.to_string_lossy().into_owned(),
        );
        super::behaviours::select(engine, &chosen).await;
    }
}

pub async fn run(hub: Shared, paths: Paths, generations: Generations) -> Result<()> {
    if let Err(error) = crate::theme_bundles::restore_copy(&paths) {
        tracing::warn!("Cannot restore the theme's wallpaper: {error}");
    }
    if let Ok(engine) = crate::process::current_exe() {
        let (paths, assets) = (paths.clone(), paths.assets());
        tokio::task::spawn_local(async move { first_wallpaper(&paths, &assets, &engine).await });
    }
    let producer = Rc::new(RefCell::new(super::active_wallpaper::Producer::default()));
    let result = tokio::select! {
        result = observe(hub.clone(), paths.clone(), generations.clone(), producer.clone()) => result,
        result = super::active_wallpaper::outputs(hub.clone(), paths, producer) => result,
    };
    if result.is_err() {
        super::active_wallpaper::unavailable(&hub)?;
    }
    if result.is_err()
        && publish(
            &hub,
            &generations,
            false,
            Some("Wallpaper monitoring is unavailable"),
        )
        .is_err()
    {
        tracing::error!("Cannot publish wallpaper monitor failure");
    }
    result
}

async fn observe(
    hub: Shared,
    paths: Paths,
    generations: Generations,
    producer: Rc<RefCell<super::active_wallpaper::Producer>>,
) -> Result<()> {
    // Native callers may name the installed helper or the running binary. The
    // legacy default names its bridge. Share directory subscriptions but retain
    // independent counters/deadlines, including when a path is a symlink.
    let mut engines = Vec::new();
    for path in [
        crate::process::current_exe()?,
        paths.tools().join("nacre-helper"),
        paths.share.join("shell/bin/nacre_shell"),
    ] {
        if !engines.contains(&path) {
            engines.push(path);
        }
    }
    let root = paths.home.join("Pictures/Wallpapers");
    let scheme = paths.state.join("scheme.json");
    let keys = engines
        .iter()
        .map(|engine| source(&paths, &root, &scheme, engine))
        .collect::<Result<Vec<_>>>()?;
    for key in &keys {
        generations.borrow_mut().entry(key.clone()).or_insert(0);
    }
    crate::wallpaper_watch::observe(&paths, engines, |changed| {
        if let Some(changed) = changed {
            let mut generations = generations.borrow_mut();
            for (index, key) in keys.iter().enumerate() {
                if changed & (1 << index) != 0 {
                    let generation = generations
                        .get_mut(key)
                        .ok_or("Wallpaper source disappeared")?;
                    *generation = generation
                        .checked_add(1)
                        .filter(|n| *n <= MAX_SAFE_INTEGER)
                        .ok_or("Wallpaper generation exhausted")?;
                }
            }
        } else {
            let failures = hub
                .borrow()
                .services
                .get("wallpaper-watch")
                .and_then(|v| v["failures"].as_u64())
                .unwrap_or(0) as usize;
            hub.borrow_mut()
                .service("wallpaper-watch", "running", failures)?;
        }
        publish(&hub, &generations, true, None)?;
        producer.borrow_mut().refresh(&hub, &paths)?;
        Ok(producer.borrow().watched.clone())
    })
    .await
}

fn changed(last: Option<u64>, current: u64) -> Result<u64> {
    match last {
        None => Ok(0), // Unlike network-state watch, wallpaper-watch has no initial line.
        Some(last) => current
            .checked_sub(last)
            .ok_or_else(|| "Wallpaper generation went backwards".into()),
    }
}

async fn watch_messages(
    mut connection: client::Client,
    key: &str,
    explicit: bool,
) -> Result<Option<i32>> {
    let mut mirror = Mirror::default();
    mirror.receive(&connection.welcome);
    connection.methods.clear();
    connection.welcome = Message::Ping { id: Id::Integer(0) };
    framing::write(
        &mut connection.writer,
        &Message::Sub {
            topics: vec![TOPIC.into()],
        },
    )
    .await?;
    let mut last = None;
    loop {
        let read = connection.reader.next();
        let message = if last.is_some() {
            read.await?
        } else {
            tokio::time::timeout(Duration::from_secs(10), read).await??
        }
        .ok_or("Daemon wallpaper stream ended")?;
        if let Message::Error { err } = &message {
            return Err(err.clone().into());
        }
        match mirror.receive(&message) {
            Update::Resync(topic) => {
                framing::write(
                    &mut connection.writer,
                    &Message::Resync {
                        topics: vec![topic],
                    },
                )
                .await?
            }
            Update::Changed(topic) if topic == TOPIC => {
                let state: WallpaperWatch = serde_json::from_value(mirror.topics[TOPIC].1.clone())?;
                state.validate()?;
                if last.is_none() && !state.available && state.error.is_none() {
                    continue;
                }
                if !state.available {
                    return Err("Daemon wallpaper monitoring is unavailable".into());
                }
                let Some(current) = state.generations.get(key).copied() else {
                    if last.is_none() && !explicit {
                        return Ok(None);
                    }
                    return Err("Daemon wallpaper source is unavailable".into());
                };
                for _ in 0..changed(last, current)? {
                    writeln!(
                        std::io::stdout(),
                        "{}",
                        json::dumps(&json!({"changed":true}), false)?
                    )?;
                }
                std::io::stdout().flush()?;
                last = Some(current);
            }
            _ => {}
        }
    }
}

pub fn watch(paths: &Paths, root: &Path, scheme: &Path, engine: &Path) -> Result<Option<i32>> {
    let explicit = std::env::var_os("NACRE_DAEMON_SOCKET").is_some();
    if !explicit && std::env::var_os("XDG_RUNTIME_DIR").is_none_or(|p| !Path::new(&p).is_absolute())
    {
        return Ok(None);
    }
    let key = source(paths, root, scheme, engine)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(2)
        .build()?;
    runtime.block_on(async {
        let mut connection = match client::connect().await {
            Ok(connection) => connection,
            Err(client::ConnectError::Absent) if !explicit => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if !matches!(&connection.welcome, Message::Welcome { topics, .. } if topics.get(TOPIC) == Some(&1)) {
            let status = connection.call("daemon.status", json!({}), Some(1000)).await?;
            if !explicit && status["safe"] != true { return Ok(None); }
            return Err("Daemon wallpaper watch is unavailable".into());
        }
        tokio::select! {
            result = watch_messages(connection, &key, explicit) => result,
            closed = client::output_closed() => { closed?; Ok(Some(0)) },
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initial_snapshot_is_silent_and_coalesced_changes_keep_the_legacy_line_count() {
        assert_eq!(changed(None, 5).unwrap(), 0);
        assert_eq!(changed(Some(5), 8).unwrap(), 3);
        assert_eq!(changed(Some(8), 8).unwrap(), 0);
        assert!(changed(Some(8), 7).is_err());
    }
    #[test]
    fn watch_identity_includes_each_path_and_preserves_engine_aliases() -> Result<()> {
        let home = tempfile::tempdir()?;
        let paths = Paths::new(home.path());
        let root = home.path().join("pictures");
        let scheme = home.path().join("scheme.json");
        let engine = home.path().join("helper");
        std::fs::write(&engine, "fixture")?;
        let alias = home.path().join("alias");
        std::os::unix::fs::symlink(&engine, &alias)?;
        let key = source(&paths, &root, &scheme, &engine)?;
        assert_ne!(key, source(&paths, &root, &scheme, &alias)?);
        assert_ne!(key, source(&paths, &root.join("nested"), &scheme, &engine)?);
        assert_ne!(
            key,
            source(&paths, &root, &scheme.with_extension("other"), &engine)?
        );
        Ok(())
    }
    #[test]
    fn first_start_selects_the_first_bundled_wallpaper_only_without_a_presented_one() -> Result<()>
    {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir()?;
        let paths = Paths::new(home.path());
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nacre/shell-tools");
        let engine = home.path().join("engine");
        let calls = home.path().join("calls");
        std::fs::write(
            &engine,
            format!("#!/bin/sh\necho \"$3\" >> '{}'\n", calls.display()),
        )?;
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755))?;
        let run = || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(first_wallpaper(&paths, &assets, &engine))
        };
        // Setup seeds presentation.json and wallpaper/last.txt, both naming the bundled demo (deployment/core).
        let demo = "/usr/share/nacre/nacre/shell-tools/demo-wallpapers/jellyfish.jpg";
        std::fs::create_dir_all(paths.state.join("wallpaper"))?;
        std::fs::write(
            paths.state.join("presentation.json"),
            format!(r#"{{"poster":"{demo}"}}"#),
        )?;
        std::fs::write(paths.state.join("wallpaper/last.txt"), format!("{demo}\n"))?;
        run();
        let first = std::fs::read_to_string(&calls)?;
        assert!(first
            .trim()
            .starts_with(paths.cache.join("demo-wallpapers").to_str().unwrap()));
        assert!(first.trim().ends_with("jellyfish.jpg"));
        // An applied wallpaper (media.json) or an older install's own last.txt: no first-start apply over it.
        let seeded = std::fs::read_to_string(paths.state.join("wallpaper/last.txt"))?;
        for (file, content) in [
            ("media.json", "{}"),
            ("last.txt", "/home/user/Pictures/Wallpapers/own.jpg\n"),
        ] {
            std::fs::remove_file(&calls)?;
            std::fs::write(paths.state.join("wallpaper").join(file), content)?;
            run();
            assert!(!calls.exists(), "{file} marks an applied wallpaper");
            if file == "media.json" {
                std::fs::remove_file(paths.state.join("wallpaper/media.json"))?;
            }
            std::fs::write(&calls, "")?;
        }
        // A record naming a bundled demo that is gone is applied over; one that is still there is kept.
        let gone = home.path().join("old/demo-wallpapers/forest.jpg");
        let kept = home.path().join("old/demo-wallpapers/aurora.jpg");
        std::fs::create_dir_all(kept.parent().ok_or("Missing folder")?)?;
        std::fs::write(&kept, b"still shipped")?;
        for (path, applies) in [(&gone, true), (&kept, false)] {
            std::fs::remove_file(&calls)?;
            std::fs::write(
                paths.state.join("wallpaper/media.json"),
                json!({ "path": path }).to_string(),
            )?;
            run();
            assert_eq!(calls.exists(), applies, "{}", path.display());
            std::fs::write(&calls, "")?;
        }
        std::fs::remove_file(paths.state.join("wallpaper/media.json"))?;
        std::fs::write(paths.state.join("wallpaper/last.txt"), seeded)?;
        Ok(())
    }
}
