// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! `skiff-cli`: send and receive from a terminal, using the same engine as the app.

use std::io::{BufRead, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use skiff_core::protocol::DEFAULT_TRANSFER_PORT;
use skiff_core::{fmt, Engine, Platform, Settings, Transfer, TransferStatus};

const HELP: &str = "\
Skiff CLI - fast file sharing over your local network

USAGE:
    skiff-cli scan    [OPTIONS]
    skiff-cli receive [OPTIONS] [--dir PATH] [--yes] [--once]
    skiff-cli send    [OPTIONS] <TARGET> <PATH>...

TARGET is a device name (as shown by `scan`), an IP address, or IP:PORT.
PATH can be any mix of files and folders.

OPTIONS:
    --config PATH     Settings file to use (default: the app's settings)
    --name NAME       Device name to show to others
    --port N          TCP port to receive on (default 47801)
    --streams N       Parallel connections, 1-32
    --memory MB       Memory budget for transfer buffers
    --chunk MB        Chunk size: 1, 2, 4, 8, 16 or 32
    --dir PATH        (receive) Folder to save into
    --yes             (receive) Accept every incoming transfer
    --once            (receive) Exit after the first transfer finishes
    -h, --help        Show this help
    -V, --version     Show the version and license
";

fn print_version() {
    println!("skiff-cli {}", skiff_core::VERSION);
    println!("{}", skiff_core::COPYRIGHT);
    println!("License GPL-3.0-or-later: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.");
    println!("This is free software: you are free to change and redistribute it.");
    println!("There is NO WARRANTY, to the extent permitted by law.");
    println!("Source: {}", skiff_core::REPOSITORY);
}

struct Args {
    cmd: String,
    positional: Vec<String>,
    config: Option<PathBuf>,
    name: Option<String>,
    port: Option<u16>,
    streams: Option<u32>,
    memory: Option<u64>,
    chunk: Option<u32>,
    dir: Option<PathBuf>,
    yes: bool,
    once: bool,
}

fn parse_args() -> Result<Args> {
    let mut it = std::env::args().skip(1);
    let mut a = Args {
        cmd: String::new(),
        positional: Vec::new(),
        config: None,
        name: None,
        port: None,
        streams: None,
        memory: None,
        chunk: None,
        dir: None,
        yes: false,
        once: false,
    };
    while let Some(arg) = it.next() {
        let mut val = |flag: &str| it.next().ok_or_else(|| anyhow!("{flag} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                print_version();
                std::process::exit(0);
            }
            "--config" => a.config = Some(val("--config")?.into()),
            "--name" => a.name = Some(val("--name")?),
            "--port" => a.port = Some(val("--port")?.parse().context("--port")?),
            "--streams" => a.streams = Some(val("--streams")?.parse().context("--streams")?),
            "--memory" => a.memory = Some(val("--memory")?.parse().context("--memory")?),
            "--chunk" => a.chunk = Some(val("--chunk")?.parse().context("--chunk")?),
            "--dir" => a.dir = Some(val("--dir")?.into()),
            "--yes" | "-y" => a.yes = true,
            "--once" => a.once = true,
            s if s.starts_with('-') => bail!("unknown option {s}"),
            _ if a.cmd.is_empty() => a.cmd = arg,
            _ => a.positional.push(arg),
        }
    }
    if a.cmd.is_empty() {
        print!("{HELP}");
        std::process::exit(2);
    }
    Ok(a)
}

fn start_engine(a: &Args) -> Result<Engine> {
    let path = a.config.clone().unwrap_or_else(Settings::default_path);
    let mut s = Settings::load(&path);
    if let Some(n) = &a.name {
        s.device_name = n.clone();
    }
    if let Some(p) = a.port {
        s.port = p;
    }
    if let Some(n) = a.streams {
        s.parallel_streams = n;
    }
    if let Some(m) = a.memory {
        s.memory_budget_mb = m;
    }
    if let Some(c) = a.chunk {
        s.chunk_size_mb = c;
    }
    if let Some(d) = &a.dir {
        s.download_dir = std::path::absolute(d).unwrap_or_else(|_| d.clone());
    }
    // Overrides apply to this run only; they are not written back.
    Engine::start_with(path, s)
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("SKIFF_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode> {
    let a = parse_args()?;
    match a.cmd.as_str() {
        "scan" => scan(&a),
        "receive" | "recv" => receive(&a),
        "send" => send(&a),
        other => bail!("unknown command `{other}` (try --help)"),
    }
}

fn scan(a: &Args) -> Result<ExitCode> {
    let engine = start_engine(a)?;
    eprintln!("Scanning the local network...");
    for _ in 0..3 {
        engine.scan();
        std::thread::sleep(Duration::from_millis(1000));
    }
    let peers = engine.peers();
    if peers.is_empty() {
        println!("No devices found. Make sure Skiff is open on the other device and both are on the same network.");
    }
    for p in peers {
        println!("{:<28} {:<8} {}", p.info.name, p.info.platform.label(), p.addr());
    }
    Ok(ExitCode::SUCCESS)
}

fn receive(a: &Args) -> Result<ExitCode> {
    let engine = start_engine(a)?;
    let dev = engine.device();
    let s = engine.settings();
    println!("Receiving as \"{}\" on port {}", dev.name, engine.port());
    for (iface, ip) in engine.local_addresses() {
        println!("  reachable at {ip}:{} ({iface})", engine.port());
    }
    println!("Saving to {}", s.download_dir.display());
    println!("Waiting for transfers (Ctrl+C to quit)...");

    let stdin = std::io::stdin();
    let mut printed = std::collections::HashSet::new();
    let mut seen_any = false;
    loop {
        for req in engine.incoming() {
            println!(
                "\nIncoming from {} ({}): {} - {}, {}",
                req.from.name,
                req.ip,
                req.title,
                fmt::bytes(req.total_bytes),
                fmt::count(req.file_count, "file", "files")
            );
            let accept = if a.yes {
                true
            } else {
                print!("Accept? [y/N] ");
                std::io::stdout().flush()?;
                let mut line = String::new();
                stdin.lock().read_line(&mut line)?;
                matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
            };
            engine.respond(req.id, accept, false);
        }
        for t in engine.transfers() {
            // A fast transfer can start and finish between two polls, so any
            // transfer counts, not only one seen while active.
            seen_any = true;
            if t.is_active() {
                print_progress(&t);
            } else if printed.insert(t.id) {
                finish_line(&t);
            }
        }
        if a.once && seen_any && !engine.has_active() {
            let ok = engine.transfers().iter().all(|t| t.status() == TransferStatus::Completed);
            return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE });
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn send(a: &Args) -> Result<ExitCode> {
    let (target, paths) =
        a.positional.split_first().ok_or_else(|| anyhow!("send needs a TARGET and at least one PATH"))?;
    if paths.is_empty() {
        bail!("send needs at least one PATH");
    }
    let paths: Vec<PathBuf> = paths
        .iter()
        .map(|p| {
            let p = PathBuf::from(p);
            if !p.exists() {
                bail!("{} does not exist", p.display());
            }
            Ok(std::path::absolute(&p).unwrap_or(p))
        })
        .collect::<Result<_>>()?;

    let engine = start_engine(a)?;
    let (addr, name, platform) = resolve(&engine, target)?;
    let id = engine.send_to(addr, &name, platform, paths);
    let t = engine.transfer(id).expect("just created");
    let started = Instant::now();
    while t.is_active() {
        print_progress(&t);
        std::thread::sleep(Duration::from_millis(250));
    }
    finish_line(&t);
    eprintln!("(total wall time {})", fmt::duration(started.elapsed()));
    Ok(if t.status() == TransferStatus::Completed { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn resolve(engine: &Engine, target: &str) -> Result<(SocketAddr, String, Platform)> {
    if let Ok(addr) = target.parse::<SocketAddr>() {
        return Ok((addr, addr.ip().to_string(), Platform::Other));
    }
    if let Ok(ip) = target.parse::<IpAddr>() {
        return Ok((SocketAddr::new(ip, DEFAULT_TRANSFER_PORT), ip.to_string(), Platform::Other));
    }
    eprintln!("Looking for \"{target}\"...");
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        engine.scan();
        std::thread::sleep(Duration::from_millis(500));
        if let Some(p) = engine.peers().into_iter().find(|p| p.info.name.eq_ignore_ascii_case(target)) {
            return Ok((p.addr(), p.info.name, p.info.platform));
        }
    }
    bail!("no device named \"{target}\" found on the network (use `scan`, or pass an IP address)")
}

fn print_progress(t: &Transfer) {
    let pct = t.progress();
    let filled = (pct * 30.0) as usize;
    let eta = t.eta().map(fmt::duration).unwrap_or_else(|| "--".into());
    eprint!(
        "\r[{}{}] {:5.1}%  {} / {}  {:>11}  ETA {:>7}  {} streams  {:<14}",
        "#".repeat(filled),
        "-".repeat(30 - filled),
        pct * 100.0,
        fmt::bytes(t.bytes_done()),
        fmt::bytes(t.total_bytes()),
        fmt::speed(t.speed()),
        eta,
        t.streams(),
        t.status().label(),
    );
    let _ = std::io::stderr().flush();
}

fn finish_line(t: &Transfer) {
    let st = t.status();
    let verb = match t.direction {
        skiff_core::Direction::Send => "to",
        skiff_core::Direction::Receive => "from",
    };
    eprintln!();
    match &st {
        TransferStatus::Completed => println!(
            "Done: {} {} {} - {} in {} ({} avg){}",
            t.title(),
            verb,
            t.peer_name,
            fmt::bytes(t.total_bytes()),
            fmt::duration(t.elapsed()),
            fmt::speed(t.average_speed()),
            t.location().map(|p| format!(", saved in {}", p.display())).unwrap_or_default()
        ),
        other => {
            println!("{}: {} {} {} - {}", other.label(), t.title(), verb, t.peer_name, other.detail().unwrap_or(""))
        }
    }
}
