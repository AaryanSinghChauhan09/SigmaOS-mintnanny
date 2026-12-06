//! SigmaOS-mintnanny — CLI over the persistent mintnanny-item store.
//!
//! Commands:
//!   mintnanny-item add <id> <name> [kind] [detail]
//!   mintnanny-item list
//!   event add <id> <subject> [detail] [timestamp]
//!   event list
//!   stats
//!
//! Store location: `--store PATH`, `$SIGMAOS_MINTNANNY_STORE`, else
//! `$XDG_STATE_HOME/sigmaos/mintnanny.db`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use mintnanny::sigmananny::{
    FilterAction, FilterCategory, FilterRule, SigmaNanny, TimeLimit, TimeLimitType, UsageRecord,
};
use mintnanny::{Event, Mintnanny, MintnannyItem};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-mintnanny: {msg}");
    ExitCode::FAILURE
}

fn usage() -> ! {
    eprintln!(
        "usage: sigmaos-mintnanny [--store PATH] <command>\n\
         \n\
         commands:\n\
         \x20 mintnanny-item add <id> <name> [kind] [detail]\n\
         \x20 mintnanny-item list\n\
         \x20 event add <id> <subject> [detail] [timestamp]\n\
         \x20 event list\n\
         \x20 stats\n\
         \x20 nanny rule add|list|enable|disable|remove ...\n\
         \x20 nanny check <text>\n\
         \x20 nanny limit add|list|use|reset|check ...\n\
         \x20 nanny record <user> <app> <start> <end>\n\
         \x20 nanny usage [user]\n\
         \x20 nanny stats"
    );
    std::process::exit(2);
}

fn store_path(args: &[String]) -> Result<(PathBuf, Vec<String>), ExitCode> {
    let mut path = std::env::var("SIGMAOS_MINTNANNY_STORE")
        .map(PathBuf::from)
        .ok()
        .or_else(|| {
            std::env::var("XDG_STATE_HOME")
                .ok()
                .map(|d| PathBuf::from(d).join("sigmaos/mintnanny.db"))
        })
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/state/sigmaos/mintnanny.db"))
        })
        .unwrap_or_else(|| PathBuf::from("mintnanny.db"));
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--store" {
            match it.next() {
                Some(p) => path = PathBuf::from(p),
                None => return Err(fail("--store requires a path")),
            }
        } else {
            rest.push(a.clone());
        }
    }
    Ok((path, rest))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn nanny_path(args: &[String]) -> Result<(PathBuf, Vec<String>), ExitCode> {
    let mut path = std::env::var("SIGMAOS_SIGMANANNY_FILE")
        .map(PathBuf::from)
        .ok()
        .or_else(|| {
            std::env::var("XDG_STATE_HOME")
                .ok()
                .map(|d| PathBuf::from(d).join("sigmaos/sigmananny.json"))
        })
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/state/sigmaos/sigmananny.json"))
        })
        .unwrap_or_else(|| PathBuf::from("sigmananny.json"));
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--file" {
            match it.next() {
                Some(p) => path = PathBuf::from(p),
                None => return Err(fail("--file requires a path")),
            }
        } else {
            rest.push(a.clone());
        }
    }
    Ok((path, rest))
}

fn parse_category(s: &str) -> Option<FilterCategory> {
    Some(match s {
        "adult" | "adultcontent" => FilterCategory::AdultContent,
        "gambling" => FilterCategory::Gambling,
        "violence" => FilterCategory::Violence,
        "drugs" => FilterCategory::Drugs,
        "social" | "socialmedia" => FilterCategory::SocialMedia,
        "streaming" => FilterCategory::Streaming,
        "gaming" => FilterCategory::Gaming,
        "custom" => FilterCategory::Custom,
        _ => return None,
    })
}

fn parse_action(s: &str) -> Option<FilterAction> {
    Some(match s {
        "block" => FilterAction::Block,
        "warn" => FilterAction::Warn,
        "allow" => FilterAction::Allow,
        "log" | "logonly" => FilterAction::LogOnly,
        _ => return None,
    })
}

fn parse_limit_type(s: &str) -> Option<TimeLimitType> {
    Some(match s {
        "daily" => TimeLimitType::Daily,
        "weekly" => TimeLimitType::Weekly,
        "monthly" => TimeLimitType::Monthly,
        _ => return None,
    })
}

fn action_name(a: FilterAction) -> &'static str {
    match a {
        FilterAction::Block => "block",
        FilterAction::Warn => "warn",
        FilterAction::Allow => "allow",
        FilterAction::LogOnly => "log",
        FilterAction::Unknown => "unknown",
    }
}

fn category_name(c: FilterCategory) -> &'static str {
    match c {
        FilterCategory::AdultContent => "adult",
        FilterCategory::Gambling => "gambling",
        FilterCategory::Violence => "violence",
        FilterCategory::Drugs => "drugs",
        FilterCategory::SocialMedia => "social",
        FilterCategory::Streaming => "streaming",
        FilterCategory::Gaming => "gaming",
        FilterCategory::Custom => "custom",
        FilterCategory::Unknown => "unknown",
    }
}

/// `sigmaos-mintnanny nanny ...` — parental-controls commands over the
/// persisted SigmaNanny state.
fn nanny_command(args: &[String]) -> Option<ExitCode> {
    if args.first().map(String::as_str) != Some("nanny") {
        return None;
    }
    let rest = &args[1..];
    let (path, rest) = match nanny_path(rest) {
        Ok(v) => v,
        Err(code) => return Some(code),
    };
    let Some((sub, sub_args)) = rest.split_first() else {
        return Some(fail("nanny requires a subcommand"));
    };
    let mut nanny = match SigmaNanny::load_from(&path) {
        Ok(n) => n,
        Err(e) => return Some(fail(format!("cannot load {}: {e}", path.display()))),
    };
    let mut dirty = false;
    let code = match sub.as_str() {
        "rule" => {
            match sub_args.first().map(String::as_str) {
                Some("add") => {
                    let (id, cat, act, pattern) = match (
                    sub_args.get(1),
                    sub_args.get(2),
                    sub_args.get(3),
                    sub_args.get(4),
                ) {
                    (Some(i), Some(c), Some(a), Some(p)) => (i, c, a, p),
                    _ => return Some(fail("usage: nanny rule add <id> <category> <action> <pattern> [description]")),
                };
                    let (Some(category), Some(action)) = (parse_category(cat), parse_action(act))
                    else {
                        return Some(fail("invalid category or action"));
                    };
                    let desc = sub_args.get(5).cloned().unwrap_or_default();
                    nanny.add_filter_rule(FilterRule::new(
                        id.clone(),
                        category,
                        pattern.clone(),
                        action,
                        desc,
                    ));
                    dirty = true;
                    ExitCode::SUCCESS
                }
                Some("list") => {
                    for r in nanny.list_filter_rules() {
                        println!(
                            "{}\t{}\t{}\t{}\t{}",
                            r.rule_id,
                            category_name(r.category),
                            action_name(r.action),
                            if r.enabled { "on" } else { "off" },
                            r.pattern
                        );
                    }
                    ExitCode::SUCCESS
                }
                Some(op @ ("enable" | "disable")) => {
                    let enable = op == "enable";
                    match sub_args.get(1) {
                        Some(id) => {
                            let ok = if enable {
                                nanny.enable_filter_rule(id)
                            } else {
                                nanny.disable_filter_rule(id)
                            };
                            if ok {
                                dirty = true;
                                ExitCode::SUCCESS
                            } else {
                                fail(format!("no such rule: {id}"))
                            }
                        }
                        None => fail("nanny rule enable|disable requires a rule id"),
                    }
                }
                Some("remove") => match sub_args.get(1) {
                    Some(id) => {
                        if nanny.remove_filter_rule(id).is_some() {
                            dirty = true;
                            ExitCode::SUCCESS
                        } else {
                            fail(format!("no such rule: {id}"))
                        }
                    }
                    None => fail("nanny rule remove requires a rule id"),
                },
                _ => fail("usage: nanny rule add|list|enable|disable|remove ..."),
            }
        }
        "check" => {
            let text = sub_args.join(" ");
            println!("{}", action_name(nanny.check_content(&text)));
            ExitCode::SUCCESS
        }
        "limit" => match sub_args.first().map(String::as_str) {
            Some("add") => {
                let secs = match sub_args.get(5).and_then(|s| s.parse::<u64>().ok()) {
                    Some(v) => v,
                    None => {
                        return Some(fail(
                            "usage: nanny limit add <id> <user> <app> <daily|weekly|monthly> <seconds>",
                        ));
                    }
                };
                let lt = match sub_args.get(4).and_then(|s| parse_limit_type(s)) {
                    Some(t) => t,
                    None => return Some(fail("invalid limit type")),
                };
                let (id, user, app) = match (sub_args.get(1), sub_args.get(2), sub_args.get(3)) {
                    (Some(i), Some(u), Some(a)) => (i.clone(), u.clone(), a.clone()),
                    _ => {
                        return Some(fail(
                            "usage: nanny limit add <id> <user> <app> <daily|weekly|monthly> <seconds>",
                        ));
                    }
                };
                nanny.add_time_limit(TimeLimit::new(id, user, app, lt, secs));
                dirty = true;
                ExitCode::SUCCESS
            }
            Some("list") => {
                for l in nanny.list_time_limits() {
                    println!(
                        "{}\t{}\t{}\t{:?}\t{}/{}s\t{}",
                        l.limit_id,
                        l.user_id,
                        l.application,
                        l.limit_type,
                        l.used_seconds,
                        l.limit_seconds,
                        if l.enabled { "on" } else { "off" }
                    );
                }
                ExitCode::SUCCESS
            }
            Some("use") => match (sub_args.get(1), sub_args.get(2)) {
                (Some(id), Some(secs)) => match secs.parse::<u64>() {
                    Ok(v) => {
                        if nanny.add_usage(id, v) {
                            dirty = true;
                            ExitCode::SUCCESS
                        } else {
                            fail(format!("no such limit: {id}"))
                        }
                    }
                    Err(_) => fail(format!("invalid seconds: {secs}")),
                },
                _ => fail("usage: nanny limit use <id> <seconds>"),
            },
            Some("reset") => match sub_args.get(1) {
                Some(id) => {
                    if nanny.reset_time_limit(id) {
                        dirty = true;
                        ExitCode::SUCCESS
                    } else {
                        fail(format!("no such limit: {id}"))
                    }
                }
                None => fail("nanny limit reset requires a limit id"),
            },
            Some("check") => match sub_args.get(1) {
                Some(id) => {
                    println!(
                        "{}",
                        if nanny.check_time_limit(id) {
                            "exceeded"
                        } else {
                            "ok"
                        }
                    );
                    ExitCode::SUCCESS
                }
                None => fail("nanny limit check requires a limit id"),
            },
            _ => fail("usage: nanny limit add|list|use|reset|check ..."),
        },
        "record" => match (
            sub_args.first(),
            sub_args.get(1),
            sub_args.get(2),
            sub_args.get(3),
        ) {
            (Some(u), Some(a), Some(s), Some(e)) => {
                let (Ok(start), Ok(end)) = (s.parse::<u64>(), e.parse::<u64>()) else {
                    return Some(fail("invalid start/end timestamp"));
                };
                nanny.record_usage(UsageRecord::new(u.clone(), a.clone(), start, end));
                dirty = true;
                ExitCode::SUCCESS
            }
            _ => fail("usage: nanny record <user> <app> <start> <end>"),
        },
        "usage" => match sub_args.first() {
            Some(user) => {
                for r in nanny.get_usage_by_user(user) {
                    println!(
                        "{}\t{}\t{}\t{}",
                        r.user_id, r.application, r.start_time, r.duration_seconds
                    );
                }
                ExitCode::SUCCESS
            }
            None => {
                let mut users: Vec<String> = nanny
                    .list_time_limits()
                    .iter()
                    .map(|l| l.user_id.clone())
                    .collect();
                users.sort();
                users.dedup();
                for u in users {
                    let total: u64 = nanny
                        .get_usage_by_user(&u)
                        .iter()
                        .map(|r| r.duration_seconds)
                        .sum();
                    println!("{}\t{}s", u, total);
                }
                ExitCode::SUCCESS
            }
        },
        "stats" => {
            println!("rules: {}", nanny.filter_rule_count());
            println!("limits: {}", nanny.time_limit_count());
            println!("usage-records: {}", nanny.usage_record_count());
            ExitCode::SUCCESS
        }
        _ => fail("usage: nanny rule|check|limit|usage|stats ..."),
    };
    if dirty {
        if let Err(e) = nanny.save_to(&path) {
            return Some(fail(format!("cannot save {}: {e}", path.display())));
        }
    }
    Some(code)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
    }
    if let Some(code) = nanny_command(&args) {
        return code;
    }
    let (path, rest) = match store_path(&args) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let mut store = match Mintnanny::load_from(&path) {
        Ok(s) => s,
        Err(e) => return fail(format!("cannot load {}: {e}", path.display())),
    };
    let (cmd, rest) = match rest.split_first() {
        Some((c, sub)) => (c.as_str(), sub),
        None => usage(),
    };

    let mut dirty = false;
    match cmd {
        "mintnanny-item" => match rest.first().map(String::as_str) {
            Some("add") => {
                let (id, name) = match (rest.get(1), rest.get(2)) {
                    (Some(i), Some(n)) => (i.clone(), n.clone()),
                    _ => usage(),
                };
                let kind = rest.get(3).cloned().unwrap_or_else(|| "default".into());
                let detail = rest.get(4).cloned().unwrap_or_default();
                match store.add_mintnanny_item(MintnannyItem {
                    id,
                    name,
                    kind,
                    detail,
                }) {
                    Ok(()) => dirty = true,
                    Err(e) => return fail(e),
                }
            }
            Some("list") => {
                for it in store.mintnanny_items() {
                    println!("{}\t{}\t{}\t{}", it.id, it.name, it.kind, it.detail);
                }
            }
            _ => usage(),
        },
        "event" => match rest.first().map(String::as_str) {
            Some("add") => {
                let (id, subject) = match (rest.get(1), rest.get(2)) {
                    (Some(i), Some(s)) => (i.clone(), s.clone()),
                    _ => usage(),
                };
                let detail = rest.get(3).cloned().unwrap_or_default();
                let timestamp = match rest.get(4) {
                    Some(t) => match t.parse::<u64>() {
                        Ok(v) => v,
                        Err(_) => return fail(format!("invalid timestamp: {t}")),
                    },
                    None => now(),
                };
                match store.add_event(Event {
                    id,
                    subject,
                    detail,
                    timestamp,
                }) {
                    Ok(()) => dirty = true,
                    Err(e) => return fail(e),
                }
            }
            Some("list") => {
                for e in store.events() {
                    println!("{}\t{}\t{}\t{}", e.id, e.subject, e.timestamp, e.detail);
                }
            }
            _ => usage(),
        },
        "stats" => {
            println!("mintnanny-items: {}", store.mintnanny_item_count());
            println!("events: {}", store.event_count());
        }
        _ => usage(),
    }

    if dirty {
        if let Err(e) = store.save_to(&path) {
            return fail(format!("cannot save {}: {e}", path.display()));
        }
    }
    ExitCode::SUCCESS
}
