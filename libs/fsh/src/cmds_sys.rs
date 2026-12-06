//! System, environment and shell-builtin commands.
use crate::util::{DAYS, MONTHS, datetime, days_in_month, human, strftime, weekday};
use crate::{CmdFn, Host, Io, Shell, command_names, lookup};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

pub(crate) const TABLE: &[(&str, CmdFn)] = &[
    ("date", date),
    ("cal", cal),
    ("uptime", uptime),
    ("free", free),
    ("uname", uname),
    ("hostname", hostname),
    ("whoami", whoami),
    ("id", id),
    ("groups", groups),
    ("users", users),
    ("who", who),
    ("logname", whoami),
    ("env", env),
    ("printenv", printenv),
    ("export", export),
    ("unset", unset),
    ("set", set),
    ("alias", alias),
    ("unalias", unalias),
    ("history", history),
    ("clear", clear),
    ("reset", clear),
    ("exit", exit),
    ("logout", exit),
    ("which", which),
    ("type", which),
    ("command", command),
    ("builtin", command),
    ("help", help),
    ("ps", ps),
    ("top", top),
    ("kill", kill),
    ("killall", killall),
    ("pkill", killall),
    ("dmesg", dmesg),
    ("lscpu", lscpu),
    ("nproc", nproc),
    ("arch", arch),
    ("tty", tty),
    ("mount", mount),
    ("umount", stub),
    ("lsblk", lsblk),
    ("reboot", power),
    ("shutdown", power),
    ("poweroff", power),
    ("halt", power),
    ("source", source),
    (".", source),
    ("usertest", usertest),
    ("sh", sh_cmd),
    ("bash", sh_cmd),
    ("fsh", sh_cmd),
    ("xargs", xargs),
    ("time", time),
    ("neofetch", neofetch),
    ("true", true_),
    ("false", false_),
    ("test", test),
    ("[", test),
    ("expr", expr),
    ("sleep", sleep),
    ("man", man),
    ("info", man),
    ("sudo", sudo),
    ("less", more),
    ("more", more),
    ("whatis", man),
    ("usleep", sleep),
    ("wait", true_),
    ("jobs", true_),
    ("umask", umask),
    // known Linux commands whose backing subsystem is not built yet
    ("ping", stub),
    ("ifconfig", stub),
    ("ip", stub),
    ("curl", stub),
    ("wget", stub),
    ("ssh", stub),
    ("scp", stub),
    ("telnet", stub),
    ("nc", stub),
    ("netstat", stub),
    ("ss", stub),
    ("nslookup", stub),
    ("dig", stub),
    ("traceroute", stub),
    ("nano", stub),
    ("vi", stub),
    ("vim", stub),
    ("emacs", stub),
    ("su", stub),
    ("passwd", stub),
    ("login", stub),
    ("useradd", stub),
    ("userdel", stub),
    ("usermod", stub),
    ("groupadd", stub),
    ("md5sum", stub),
    ("sha1sum", stub),
    ("sha512sum", stub),
    ("gzip", stub),
    ("gunzip", stub),
    ("tar", stub),
    ("zip", stub),
    ("unzip", stub),
    ("bzip2", stub),
    ("xz", stub),
    ("dd", stub),
    ("od", stub),
    ("lsof", stub),
    ("htop", stub),
    ("crontab", stub),
    ("systemctl", stub),
    ("service", stub),
    ("journalctl", stub),
    ("git", stub),
    ("gcc", stub),
    ("make", stub),
    ("python", stub),
    ("python3", stub),
    ("perl", stub),
    ("ssh-keygen", stub),
    ("chroot", stub),
    ("insmod", stub),
];

fn stub(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let why = match argv[0].as_str() {
        // these exist as separate EL0 programs (ping, wget, nc, host), not as built-ins of this shell
        "ping" | "wget" | "nc" => "this is a separate program: start it with 'run NAME ARGS'",
        "nslookup" | "dig" => "use the 'host' program (run host NAME)",
        "ifconfig" | "ip" | "curl" | "ssh" | "scp" | "telnet" | "netstat" | "ss" | "traceroute" => {
            "not built; the network tools are ping, wget, nc and host (docs/ROADMAP.md, M12 and M17)"
        }
        "nano" | "vi" | "vim" | "emacs" => "the text editor app arrives in milestone M11",
        "su" | "passwd" | "login" | "useradd" | "userdel" | "usermod" | "groupadd" => {
            "user management arrives in milestone M8"
        }
        "mount" | "umount" | "lsblk" | "dd" => "block devices arrive in milestone M6",
        _ => "not implemented yet",
    };
    io.error(&argv[0], why);
    127
}

fn usertest(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let name = argv.get(1).map(String::as_str).unwrap_or("hello");
    match host.spawn_demo(name) {
        Ok(pid) => {
            io.line(&format!(
                "started user process '{name}' (pid {pid}); output goes to the serial console"
            ));
            0
        }
        Err(e) => {
            io.error(
                "usertest",
                &format!("{name}: {e} (programs: hello ptrcheck init asm-hello badread badwrite)"),
            );
            1
        }
    }
}

fn true_(_s: &mut Shell, _h: &mut dyn Host, _a: &[String], _io: &mut Io) -> i32 {
    0
}
fn false_(_s: &mut Shell, _h: &mut dyn Host, _a: &[String], _io: &mut Io) -> i32 {
    1
}

fn umask(_s: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    io.line("0022");
    0
}

// ------------------------------------------------------------------ time and date

fn date(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "date", &argv[1..], "d", "uRI");
    let mut t = host.unix_time();
    if let Some(d) = o.val('d') {
        match d.strip_prefix('@').and_then(|s| s.parse::<u64>().ok()) {
            Some(v) => t = v,
            None => {
                io.error(
                    "date",
                    &format!("invalid date '{d}' (only @SECONDS is supported)"),
                );
                return 1;
            }
        }
    }
    let _ = sh;
    let fmt = o
        .pos
        .iter()
        .find_map(|p| p.strip_prefix('+'))
        .map(String::from)
        .unwrap_or_else(|| {
            if o.has('R') {
                "%a, %d %b %Y %H:%M:%S +0000".into()
            } else if o.has('I') {
                "%F".into()
            } else {
                "%a %b %e %H:%M:%S UTC %Y".into()
            }
        });
    io.line(&strftime(&fmt, t));
    0
}

fn cal(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let now = datetime(host.unix_time());
    let mut nums: Vec<i64> = Vec::new();
    for a in &argv[1..] {
        match a.parse::<i64>() {
            Ok(v) => nums.push(v),
            Err(_) => {
                io.error("cal", &format!("illegal numeric value: '{a}'"));
                return 1;
            }
        }
    }
    if nums.len() > 2 {
        io.error("cal", "too many arguments");
        return 1;
    }
    let (month, year) = match nums.len() {
        0 => (now.month, now.year),
        1 => (now.month, nums[0]),
        _ => (nums[0] as u32, nums[1]),
    };
    if !(1..=12).contains(&month) || !(1..=9999).contains(&year) {
        io.error("cal", "invalid date");
        return 1;
    }
    let title = format!("{} {}", MONTHS[month as usize - 1], year);
    io.line(&format!(
        "{}{}",
        " ".repeat(20usize.saturating_sub(title.len()) / 2),
        title
    ));
    io.line("Su Mo Tu We Th Fr Sa");
    let first = weekday(year, month, 1) as usize;
    let mut line = "   ".repeat(first);
    for d in 1..=days_in_month(year, month) {
        line.push_str(&format!("{d:>2}"));
        if (first + d as usize).is_multiple_of(7) {
            io.line(&line);
            line.clear();
        } else {
            line.push(' ');
        }
    }
    if !line.is_empty() {
        io.line(line.trim_end());
    }
    0
}

fn uptime(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let up = host.uptime_ms() / 1000;
    let o = opts!(io, "uptime", &argv[1..], "", "ps");
    if o.has('p') {
        io.line(&format!("up {} minutes", up / 60));
    } else if o.has('s') {
        io.line(&strftime("%F %T", host.unix_time().saturating_sub(up)));
    } else {
        io.line(&format!(
            " {} up {}:{:02}, 1 user, load average: 0.00, 0.00, 0.00",
            strftime("%H:%M:%S", host.unix_time()),
            up / 3600,
            up / 60 % 60
        ));
    }
    0
}

fn sleep(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.len() < 2 {
        io.error("sleep", "missing operand");
        return 1;
    }
    let mut ms: u64 = 0;
    for a in &argv[1..] {
        let (num, mult) = match a.chars().last() {
            Some('m') if argv[0] == "sleep" => (&a[..a.len() - 1], 60_000.0),
            Some('h') => (&a[..a.len() - 1], 3_600_000.0),
            Some('s') => (&a[..a.len() - 1], 1000.0),
            _ if argv[0] == "usleep" => (a.as_str(), 0.001),
            _ => (a.as_str(), 1000.0),
        };
        match num.parse::<f64>() {
            Ok(v) if v >= 0.0 => ms += (v * mult) as u64,
            _ => {
                io.error("sleep", &format!("invalid time interval '{a}'"));
                return 1;
            }
        }
    }
    host.sleep_ms(ms.min(10_000));
    0
}

fn time(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let t0 = host.uptime_ms();
    let st = if argv.len() > 1 {
        sh.run_argv(host, &argv[1..], io)
    } else {
        0
    };
    let d = host.uptime_ms() - t0;
    io.err.extend_from_slice(
        format!(
            "\nreal\t{}m{}.{:03}s\nuser\t0m0.000s\nsys\t0m0.000s\n",
            d / 60000,
            d / 1000 % 60,
            d % 1000
        )
        .as_bytes(),
    );
    st
}

// ------------------------------------------------------------------ system info

fn free(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "free", &argv[1..], "", "hkmgb");
    let m = host.mem();
    let fmt = |kib: u64| -> String {
        if o.has('h') {
            human(kib * 1024)
        } else if o.has('b') {
            (kib * 1024).to_string()
        } else if o.has('m') {
            (kib / 1024).to_string()
        } else if o.has('g') {
            (kib / 1048576).to_string()
        } else {
            kib.to_string()
        }
    };
    let used = m.total_kib.saturating_sub(m.free_kib);
    io.line(&format!(
        "{:<8}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
        "", "total", "used", "free", "shared", "buff/cache", "available"
    ));
    io.line(&format!(
        "{:<8}{:>12}{:>12}{:>12}{:>12}{:>12}{:>12}",
        "Mem:",
        fmt(m.total_kib),
        fmt(used),
        fmt(m.free_kib),
        fmt(0),
        fmt(0),
        fmt(m.free_kib)
    ));
    io.line(&format!(
        "{:<8}{:>12}{:>12}{:>12}",
        "Swap:",
        fmt(0),
        fmt(0),
        fmt(0)
    ));
    0
}

fn uname(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "uname", &argv[1..], "", "asnrvmpio");
    let host = sh
        .env
        .get("HOSTNAME")
        .cloned()
        .unwrap_or_else(|| "ferrite".into());
    let all = o.has('a');
    let mut parts: Vec<String> = Vec::new();
    if all || o.has('s') || o.flags.is_empty() {
        parts.push("Ferrite".into());
    }
    if all || o.has('n') {
        parts.push(host);
    }
    if all || o.has('r') {
        parts.push("0.0.3".into());
    }
    if all || o.has('v') {
        parts.push("#1 Ferrite 0.0.3".into());
    }
    if all || o.has('m') || o.has('p') || o.has('i') {
        parts.push("aarch64".into());
    }
    if all || o.has('o') {
        parts.push("Ferrite".into());
    }
    io.line(&parts.join(" "));
    0
}

fn hostname(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if let Some(n) = argv.get(1) {
        if sh.uid != 0 {
            io.error("hostname", "you must be root to change the host name");
            return 1;
        }
        sh.env.insert("HOSTNAME".into(), n.clone());
        let _ = sh
            .vfs
            .write_file("/", "/etc/hostname", format!("{n}\n").as_bytes(), false);
    } else {
        let h = sh.env.get("HOSTNAME").cloned().unwrap_or_default();
        io.line(&h);
    }
    0
}

fn whoami(sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    let n = sh.user_name(sh.uid);
    io.line(&n);
    0
}

fn id(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "id", &argv[1..], "", "ugnGr");
    let (u, g) = (sh.user_name(sh.uid), sh.group_name(sh.gid));
    if o.has('u') {
        if o.has('n') {
            io.line(&u)
        } else {
            io.line(&sh.uid.to_string())
        }
    } else if o.has('g') {
        if o.has('n') {
            io.line(&g)
        } else {
            io.line(&sh.gid.to_string())
        }
    } else {
        io.line(&format!(
            "uid={}({u}) gid={}({g}) groups={}({g})",
            sh.uid, sh.gid, sh.gid
        ));
    }
    0
}

fn groups(sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    let g = sh.group_name(sh.gid);
    io.line(&g);
    0
}

fn users(sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    let u = sh.user_name(sh.uid);
    io.line(&u);
    0
}

fn who(sh: &mut Shell, host: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    let u = sh.user_name(sh.uid);
    io.line(&format!(
        "{u:<9}tty1         {}",
        strftime(
            "%F %H:%M",
            host.unix_time().saturating_sub(host.uptime_ms() / 1000)
        )
    ));
    0
}

fn lscpu(_sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    for l in [
        "Architecture:        aarch64",
        "CPU op-mode(s):      64-bit",
        "Byte Order:          Little Endian",
        "CPU(s):              1",
        "Vendor ID:           ARM",
        "Model name:          QEMU Virtual CPU (max)",
    ] {
        io.line(l);
    }
    0
}

fn nproc(_sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    io.line("1");
    0
}
fn arch(_sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    io.line("aarch64");
    0
}
fn tty(_sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    io.line("/dev/tty1");
    0
}
fn mount(_sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    io.line("ramfs on / type ramfs (rw,relatime)");
    0
}
fn lsblk(_sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    io.line("NAME MAJ:MIN RM SIZE RO TYPE MOUNTPOINTS");
    0
}

fn dmesg(_sh: &mut Shell, host: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    for l in host.kernel_log() {
        io.line(&l);
    }
    0
}

fn neofetch(sh: &mut Shell, host: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    let m = host.mem();
    let up = host.uptime_ms() / 1000;
    let (w, h) = host.screen();
    let user = sh.user_name(sh.uid);
    let hn = sh.env.get("HOSTNAME").cloned().unwrap_or_default();
    let rows = [
        format!("{user}@{hn}"),
        "-".repeat(user.len() + hn.len() + 1),
        "OS: Ferrite OS 0.0.3 aarch64".to_string(),
        "Kernel: ferrite 0.0.3".to_string(),
        format!("Uptime: {} mins", up / 60),
        format!("Shell: fsh ({} commands)", command_names().len()),
        format!("Resolution: {w}x{h}"),
        "CPU: QEMU Virtual CPU (max)".to_string(),
        format!(
            "Memory: {}MiB / {}MiB",
            m.total_kib.saturating_sub(m.free_kib) / 1024,
            m.total_kib / 1024
        ),
    ];
    let art = [
        "   ______   ",
        "  / ____/__ ",
        " / /_  / _ \\",
        "/ __/ /  __/",
        "/_/    \\___/ ",
        "            ",
        "  100% Rust ",
        "            ",
        "            ",
    ];
    for (a, r) in art.iter().zip(rows.iter()) {
        io.line(&format!("{a}  {r}"));
    }
    0
}

// ------------------------------------------------------------------ environment / shell state

fn env(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let mut i = 1;
    let mut temp: Vec<(String, String)> = Vec::new();
    while i < argv.len() {
        if let Some((k, v)) = argv[i].split_once('=') {
            temp.push((k.to_string(), v.to_string()));
            i += 1;
        } else {
            break;
        }
    }
    if i < argv.len() {
        let saved = sh.env.clone();
        for (k, v) in temp {
            sh.env.insert(k, v);
        }
        let st = sh.run_argv(host, &argv[i..], io);
        sh.env = saved;
        return st;
    }
    for (k, v) in &sh.env {
        io.line(&format!("{k}={v}"));
    }
    0
}

fn printenv(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.len() == 1 {
        for (k, v) in &sh.env {
            io.line(&format!("{k}={v}"));
        }
        return 0;
    }
    let mut st = 0;
    for k in &argv[1..] {
        match sh.env.get(k) {
            Some(v) => io.line(v),
            None => st = 1,
        }
    }
    st
}

fn export(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.len() == 1 {
        for (k, v) in &sh.env {
            io.line(&format!("declare -x {k}=\"{v}\""));
        }
        return 0;
    }
    for a in &argv[1..] {
        if let Some((k, v)) = a.split_once('=') {
            sh.env.insert(k.to_string(), v.to_string());
        } else {
            sh.env.entry(a.clone()).or_default();
        }
    }
    0
}

fn unset(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], _io: &mut Io) -> i32 {
    for a in &argv[1..] {
        sh.env.remove(a);
    }
    0
}

fn set(sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    for (k, v) in &sh.env {
        io.line(&format!("{k}={v}"));
    }
    0
}

fn alias(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.len() == 1 {
        for (k, v) in &sh.aliases {
            io.line(&format!("alias {k}='{v}'"));
        }
        return 0;
    }
    let mut st = 0;
    for a in &argv[1..] {
        match a.split_once('=') {
            Some((k, v)) => {
                sh.aliases.insert(k.to_string(), v.to_string());
            }
            None => match sh.aliases.get(a) {
                Some(v) => io.line(&format!("alias {a}='{v}'")),
                None => {
                    io.error("alias", &format!("{a}: not found"));
                    st = 1;
                }
            },
        }
    }
    st
}

fn unalias(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let mut st = 0;
    for a in &argv[1..] {
        if a == "-a" {
            sh.aliases.clear();
        } else if sh.aliases.remove(a).is_none() {
            io.error("unalias", &format!("{a}: not found"));
            st = 1;
        }
    }
    st
}

fn history(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.get(1).map(String::as_str) == Some("-c") {
        sh.history.clear();
        return 0;
    }
    let n = match argv.get(1) {
        None => usize::MAX,
        Some(a) => match a.parse::<usize>() {
            Ok(n) => n,
            Err(_) => {
                io.error("history", &format!("{a}: numeric argument required"));
                return 1;
            }
        },
    };
    let start = sh.history.len().saturating_sub(n);
    for (i, l) in sh.history.iter().enumerate().skip(start) {
        io.line(&format!("{:>5}  {l}", i + 1));
    }
    0
}

fn clear(sh: &mut Shell, _h: &mut dyn Host, _a: &[String], _io: &mut Io) -> i32 {
    sh.clear = true;
    0
}

fn exit(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let code = match argv.get(1) {
        None => sh.status,
        Some(a) => match a.parse::<i32>() {
            Ok(c) => c,
            Err(_) => {
                // bash reports the error and still exits, with status 2.
                io.error("exit", &format!("{a}: numeric argument required"));
                2
            }
        },
    };
    sh.exit = Some(code);
    code
}

fn which(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let is_type = argv[0] == "type";
    let mut st = 0;
    for n in &argv[1..] {
        if let Some(v) = sh.aliases.get(n) {
            io.line(&if is_type {
                format!("{n} is aliased to '{v}'")
            } else {
                format!("{n}: aliased to {v}")
            });
        } else if lookup(n).is_some() {
            io.line(&if is_type {
                format!("{n} is /bin/{n}")
            } else {
                format!("/bin/{n}")
            });
        } else {
            if is_type {
                io.error("type", &format!("{n}: not found"));
            }
            st = 1;
        }
    }
    st
}

fn command(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    match argv.get(1).map(String::as_str) {
        None => 0,
        Some("-v") | Some("-V") => {
            let mut st = 0;
            for n in &argv[2..] {
                if lookup(n).is_some() {
                    io.line(&format!("/bin/{n}"));
                } else if let Some(v) = sh.aliases.get(n) {
                    io.line(&format!("alias {n}='{v}'"));
                } else {
                    st = 1;
                }
            }
            st
        }
        Some(_) => sh.run_argv(host, &argv[1..], io),
    }
}

fn help(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if let Some(n) = argv.get(1) {
        if lookup(n).is_some() {
            io.line(&format!(
                "{n}: command (run '{n} --help' for usage; binary stub at /bin/{n})"
            ));
            return 0;
        }
        io.error("help", &format!("no help topics match '{n}'"));
        return 1;
    }
    io.line("Ferrite shell (fsh). Supported commands:");
    let names = command_names();
    let mut line = String::new();
    for n in names {
        if line.len() + n.len() + 1 > 76 {
            io.line(&line);
            line.clear();
        }
        line.push_str(n);
        line.push(' ');
    }
    io.line(&line);
    io.line("\nOperators: | && || ; > >> < 2> 2>&1 $VAR $(cmd) $((expr)) globs (* ? [..]) ~ ; Tab completes, Up/Down = history.");
    0
}

fn man(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    match argv.get(1) {
        Some(n) => io.error(
            "man",
            &format!("No manual entry for {n} (try 'help {n}' or '{n} --help')"),
        ),
        None => io.error("man", "What manual page do you want?"),
    }
    1
}

fn sudo(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.len() < 2 {
        io.error("sudo", "usage: sudo COMMAND");
        return 1;
    }
    if sh.uid != 0 {
        io.error(
            "sudo",
            "privilege elevation arrives with user management (milestone M8)",
        );
        return 1;
    }
    sh.run_argv(host, &argv[1..], io)
}

fn more(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let mut a = argv.to_vec();
    a[0] = "cat".into();
    sh.run_argv(host, &a, io)
}

// ------------------------------------------------------------------ processes

fn ps(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "ps", &argv[1..], "", "aeflux");
    let procs = host.processes();
    let full = o.has('a')
        || o.has('e')
        || o.has('f')
        || o.has('u')
        || o.has('x')
        || argv.iter().any(|a| a == "aux" || a == "ef" || a == "-ef");
    if full {
        io.line("USER         PID %CPU %MEM    VSZ   RSS TTY      STAT START   TIME COMMAND");
        for p in procs {
            io.line(&format!(
                "root     {:>7}  0.0  0.1 {:>6} {:>5} tty1     {}    00:00   0:00 {}",
                p.pid,
                p.mem_kib * 4,
                p.mem_kib,
                p.state,
                p.name
            ));
        }
    } else {
        io.line("    PID TTY          TIME CMD");
        for p in procs.iter().filter(|p| p.name == "fsh" || p.name == "ps") {
            io.line(&format!("{:>7} tty1     00:00:00 {}", p.pid, p.name));
        }
        io.line(&format!("{:>7} tty1     00:00:00 ps", 9999));
    }
    0
}

fn top(_sh: &mut Shell, host: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    let m = host.mem();
    let up = host.uptime_ms() / 1000;
    let procs = host.processes();
    io.line(&format!(
        "top - {} up {}:{:02},  1 user,  load average: 0.00, 0.00, 0.00",
        strftime("%H:%M:%S", host.unix_time()),
        up / 3600,
        up / 60 % 60
    ));
    io.line(&format!(
        "Tasks: {} total,   1 running, {} sleeping",
        procs.len(),
        procs.len().saturating_sub(1)
    ));
    io.line("%Cpu(s):  0.0 us,  0.0 sy,  0.0 ni,100.0 id");
    io.line(&format!(
        "KiB Mem : {:>9} total, {:>9} free, {:>9} used",
        m.total_kib,
        m.free_kib,
        m.total_kib.saturating_sub(m.free_kib)
    ));
    io.line("");
    io.line("    PID USER      %CPU %MEM     RES S COMMAND");
    for p in procs {
        io.line(&format!(
            "{:>7} root       0.0  0.1 {:>7} {} {}",
            p.pid, p.mem_kib, p.state, p.name
        ));
    }
    0
}

fn kill(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let _ = sh;
    let args: Vec<&String> = argv[1..]
        .iter()
        .filter(|a| !(a.starts_with('-') && a.len() > 1))
        .collect();
    if argv.get(1).map(String::as_str) == Some("-l") {
        io.line("HUP INT QUIT KILL TERM");
        return 0;
    }
    if args.is_empty() {
        io.error(
            "kill",
            "usage: kill [-s sigspec | -n signum | -sigspec] pid ...",
        );
        return 1;
    }
    let mut st = 0;
    for a in args {
        match a.parse::<u32>() {
            Ok(pid) => {
                if !host.kill(pid) {
                    io.error(
                        "kill",
                        &format!("({pid}) - No such process or operation not permitted"),
                    );
                    st = 1;
                }
            }
            Err(_) => {
                io.error(
                    "kill",
                    &format!("{a}: arguments must be process or job IDs"),
                );
                st = 1;
            }
        }
    }
    st
}

fn killall(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let Some(name) = argv.iter().skip(1).find(|a| !a.starts_with('-')) else {
        io.error(&argv[0], "no process name given");
        return 1;
    };
    let pids: Vec<u32> = host
        .processes()
        .iter()
        .filter(|p| &p.name == name)
        .map(|p| p.pid)
        .collect();
    if pids.is_empty() {
        io.error(&argv[0], &format!("{name}: no process found"));
        return 1;
    }
    for p in pids {
        host.kill(p);
    }
    0
}

fn power(_sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let reboot = argv[0] == "reboot" || argv.iter().any(|a| a == "-r");
    io.line(if reboot {
        "System is going down for reboot NOW!"
    } else {
        "System is going down for poweroff NOW!"
    });
    host.power(reboot);
    0
}

// ------------------------------------------------------------------ scripting helpers

fn source(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let Some(f) = argv.get(1) else {
        io.error(&argv[0], "filename argument required");
        return 2;
    };
    match sh.vfs.read_file(&sh.cwd.clone(), f) {
        Ok(d) => {
            let t = String::from_utf8_lossy(&d).to_string();
            sh.run_script(host, &t, io)
        }
        Err(e) => {
            io.error(&argv[0], &format!("{f}: {}", e.msg()));
            1
        }
    }
}

fn sh_cmd(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.get(1).map(String::as_str) == Some("-c") {
        let Some(cmd) = argv.get(2) else {
            io.error(&argv[0], "-c: option requires an argument");
            return 2;
        };
        let (out, st) = sh.capture(host, cmd);
        io.out.extend(out);
        return st;
    }
    if argv.len() > 1 {
        let mut a = argv.to_vec();
        a[0] = "source".into();
        return source(sh, host, &a, io);
    }
    let stdin = String::from_utf8_lossy(&core::mem::take(&mut io.stdin)).to_string();
    sh.run_script(host, &stdin, io)
}

fn xargs(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "xargs", &argv[1..], "nIdL", "0tr");
    let items: Vec<String> = {
        let t = String::from_utf8_lossy(&core::mem::take(&mut io.stdin)).to_string();
        if o.has('0') {
            t.split('\0')
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        } else {
            t.split_whitespace().map(String::from).collect()
        }
    };
    let cmd: Vec<String> = if o.pos.is_empty() {
        vec!["echo".into()]
    } else {
        o.pos.clone()
    };
    if items.is_empty() {
        return 0;
    }
    let mut st = 0;
    let runs: Vec<Vec<String>> = if let Some(rep) = o.val('I') {
        items
            .iter()
            .map(|it| cmd.iter().map(|c| c.replace(rep, it)).collect())
            .collect()
    } else {
        let n = match o.val('n') {
            None => items.len(),
            Some(v) => match v.parse::<usize>() {
                Ok(n) if n > 0 => n,
                _ => {
                    io.error("xargs", &format!("invalid number for -n option: '{v}'"));
                    return 1;
                }
            },
        };
        items
            .chunks(n)
            .map(|ch| cmd.iter().cloned().chain(ch.iter().cloned()).collect())
            .collect()
    };
    for a in runs {
        if o.has('t') {
            io.err
                .extend_from_slice(format!("{}\n", a.join(" ")).as_bytes());
        }
        let mut sub = Io::new(Vec::new(), false);
        let s = sh.run_argv(host, &a, &mut sub);
        io.out.extend(sub.out);
        io.err.extend(sub.err);
        if s != 0 {
            st = 123;
        }
    }
    st
}

// ------------------------------------------------------------------ test / expr

fn test(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let mut args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    if argv[0] == "[" {
        if args.last() != Some(&"]") {
            io.error("[", "missing ']'");
            return 2;
        }
        args.pop();
    }
    match eval_test(sh, &args) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            io.error(&argv[0], &e);
            2
        }
    }
}

fn eval_test(sh: &Shell, a: &[&str]) -> Result<bool, String> {
    if a.is_empty() {
        return Ok(false);
    }
    if let Some(i) = a.iter().position(|&x| x == "-o") {
        return Ok(eval_test(sh, &a[..i])? || eval_test(sh, &a[i + 1..])?);
    }
    if let Some(i) = a.iter().position(|&x| x == "-a") {
        return Ok(eval_test(sh, &a[..i])? && eval_test(sh, &a[i + 1..])?);
    }
    if a[0] == "!" {
        return Ok(!eval_test(sh, &a[1..])?);
    }
    if a.len() >= 3 && a[0] == "(" && a[a.len() - 1] == ")" {
        return eval_test(sh, &a[1..a.len() - 1]);
    }
    match a.len() {
        1 => Ok(!a[0].is_empty()),
        2 => {
            let st = sh.vfs.stat(&sh.cwd, a[1], true);
            Ok(match a[0] {
                "-e" => st.is_ok(),
                "-f" => st.map(|s| s.kind == '-').unwrap_or(false),
                "-d" => st.map(|s| s.kind == 'd').unwrap_or(false),
                "-L" | "-h" => sh
                    .vfs
                    .stat(&sh.cwd, a[1], false)
                    .map(|s| s.kind == 'l')
                    .unwrap_or(false),
                "-s" => st.map(|s| s.size > 0).unwrap_or(false),
                "-r" | "-w" => st.is_ok(),
                "-x" => st
                    .map(|s| s.mode & 0o111 != 0 || s.kind == 'd')
                    .unwrap_or(false),
                "-z" => a[1].is_empty(),
                "-n" => !a[1].is_empty(),
                op => return Err(format!("unary operator expected: {op}")),
            })
        }
        3 => {
            let (l, op, r) = (a[0], a[1], a[2]);
            let ints = || -> Result<(i64, i64), String> {
                Ok((
                    l.trim()
                        .parse()
                        .map_err(|_| format!("integer expression expected: {l}"))?,
                    r.trim()
                        .parse()
                        .map_err(|_| format!("integer expression expected: {r}"))?,
                ))
            };
            Ok(match op {
                "=" | "==" => l == r,
                "!=" => l != r,
                "<" => l < r,
                ">" => l > r,
                "-eq" => ints().map(|(x, y)| x == y)?,
                "-ne" => ints().map(|(x, y)| x != y)?,
                "-lt" => ints().map(|(x, y)| x < y)?,
                "-le" => ints().map(|(x, y)| x <= y)?,
                "-gt" => ints().map(|(x, y)| x > y)?,
                "-ge" => ints().map(|(x, y)| x >= y)?,
                _ => return Err(format!("binary operator expected: {op}")),
            })
        }
        _ => Err("too many arguments".into()),
    }
}

fn expr(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.len() < 2 {
        io.error("expr", "missing operand");
        return 2;
    }
    if argv[1] == "length" && argv.len() == 3 {
        io.line(&argv[2].chars().count().to_string());
        return 0;
    }
    if argv[1] == "substr" && argv.len() == 5 {
        let (Ok(p), Ok(l)) = (argv[3].parse::<i64>(), argv[4].parse::<i64>()) else {
            io.error("expr", "non-integer argument");
            return 2;
        };
        // Like GNU expr: a position or length below 1 selects nothing.
        let out: String = if p < 1 || l < 1 {
            String::new()
        } else {
            argv[2]
                .chars()
                .skip((p - 1) as usize)
                .take(l as usize)
                .collect()
        };
        io.line(&out);
        return if out.is_empty() { 1 } else { 0 };
    }
    let e = argv[1..].join(" ");
    let mut none = |_: &str| 0i64;
    match crate::util::eval_arith(&e, &mut none) {
        Ok(v) => {
            io.line(&v.to_string());
            if v == 0 { 1 } else { 0 }
        }
        Err(m) => {
            io.error("expr", &m);
            2
        }
    }
}

#[allow(dead_code)]
fn _unused() -> usize {
    DAYS.len()
}
