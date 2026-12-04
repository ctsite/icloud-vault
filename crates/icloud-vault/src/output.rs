//! What the commands print: structural summaries (counts, states, times)
//! by default, JSON with `--json`. Nothing personal is printed unless
//! asked for: Apple IDs are masked, file names appear only with
//! `--show-paths`.

use anyhow::Result;
use icv_catalog::{Account, AssetId, IcloudState, TrashItem, VaultPolicy};
use icv_engine::SyncReport;
use serde::Serialize;

use crate::Ctx;

pub fn print<T: Serialize>(ctx: &Ctx, value: &T, text: impl FnOnce() -> String) {
    if ctx.json {
        match serde_json::to_string_pretty(value) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("cannot encode the result: {e}"),
        }
    } else {
        println!("{}", text());
    }
}

/// `jo***@example.com`.
pub fn mask_apple_id(id: &str) -> String {
    match id.split_once('@') {
        Some((local, domain)) => {
            let keep: String = local.chars().take(2).collect();
            format!("{keep}***@{domain}")
        }
        None => {
            let keep: String = id.chars().take(2).collect();
            format!("{keep}***")
        }
    }
}

fn when(ms: Option<i64>) -> String {
    match ms {
        None => "never".into(),
        Some(t) => {
            let ago = (icv_catalog::time::now_ms() - t).max(0) / 1000;
            match ago {
                0..=119 => format!("{ago} s ago"),
                120..=7199 => format!("{} min ago", ago / 60),
                7200..=172_799 => format!("{} h ago", ago / 3600),
                _ => format!("{} days ago", ago / 86_400),
            }
        }
    }
}

#[derive(Serialize)]
struct AccountView<'a> {
    id: i64,
    name: &'a str,
    apple_id: String,
    /// The account folder (null: the older layout).
    folder: Option<&'a str>,
    /// The photos folder.
    backup_dir: &'a str,
    files_dir: Option<&'a str>,
    layout: &'a str,
    enabled: bool,
    status: &'a str,
    status_detail: Option<&'a str>,
    last_sync_at: Option<i64>,
    last_success_at: Option<i64>,
    policy: VaultPolicy,
    deletions_held_at: Option<i64>,
    options: &'a serde_json::Value,
    filters: &'a serde_json::Value,
    schedule: &'a serde_json::Value,
}

fn view(a: &Account, reveal: bool) -> AccountView<'_> {
    AccountView {
        id: a.id.get(),
        name: &a.display_name,
        apple_id: if reveal {
            a.apple_id.clone()
        } else {
            mask_apple_id(&a.apple_id)
        },
        folder: a.base_dir.as_deref(),
        backup_dir: &a.backup_dir,
        files_dir: a.files_dir.as_deref(),
        layout: &a.layout_template,
        enabled: a.enabled,
        status: a.status.as_str(),
        status_detail: a.status_detail.as_deref(),
        last_sync_at: a.last_sync_at,
        last_success_at: a.last_success_at,
        policy: a.policy,
        deletions_held_at: a.deletions_held_at,
        options: &a.options,
        filters: &a.filters,
        schedule: &a.schedule,
    }
}

pub fn accounts(ctx: &Ctx, reveal: bool) -> Result<u8> {
    let all = ctx.catalog.reader()?.accounts()?;
    let views: Vec<_> = all.iter().map(|a| view(a, reveal)).collect();
    print(ctx, &views, || {
        if all.is_empty() {
            return "no accounts".into();
        }
        all.iter()
            .map(|a| {
                format!(
                    "{:>4}  {:<16} {:<22} {:<12} last success {}",
                    a.id.get(),
                    a.display_name,
                    if reveal {
                        a.apple_id.clone()
                    } else {
                        mask_apple_id(&a.apple_id)
                    },
                    a.status.as_str(),
                    when(a.last_success_at)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(0)
}

/// Each account's folders and the last move of them.
pub fn folders(ctx: &Ctx) -> Result<u8> {
    let r = ctx.catalog.reader()?;
    let mut rows = Vec::new();
    for a in r.accounts()? {
        let last = r.latest_folder_move(a.id)?;
        rows.push(serde_json::json!({
            "account": a.id.get(),
            "name": a.display_name,
            "layout": if a.base_dir.is_some() { "account" } else { "older" },
            "folder": a.base_dir,
            "custom": a.base_custom,
            "photos": a.backup_dir,
            "files": a.files_dir,
            "lastMove": last.map(|m| serde_json::json!({
                "cause": m.cause.as_str(),
                "state": m.state.as_str(),
                "reason": m.reason,
                "args": m.reason_args,
            })),
        }));
    }
    print(ctx, &rows, || {
        if rows.is_empty() {
            return "no accounts".into();
        }
        rows.iter()
            .map(|v| {
                let last = &v["lastMove"];
                let moved = if last.is_null() {
                    String::new()
                } else {
                    format!(
                        "  last move: {} {}{}",
                        last["cause"].as_str().unwrap_or_default(),
                        last["state"].as_str().unwrap_or_default(),
                        last["reason"]
                            .as_str()
                            .map(|r| format!(" ({r})"))
                            .unwrap_or_default()
                    )
                };
                format!(
                    "{:>4}  {:<16} {:<7} {}{}",
                    v["account"],
                    v["name"].as_str().unwrap_or_default(),
                    v["layout"].as_str().unwrap_or_default(),
                    v["folder"]
                        .as_str()
                        .or(v["photos"].as_str())
                        .unwrap_or_default(),
                    moved
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(0)
}

pub fn account(ctx: &Ctx, a: &Account, reveal: bool) -> Result<u8> {
    let v = view(a, reveal);
    print(ctx, &v, || {
        serde_json::to_string_pretty(&v).unwrap_or_default()
    });
    Ok(0)
}

pub fn status(ctx: &Ctx, account: Option<&str>) -> Result<u8> {
    let accounts = match account {
        Some(a) => vec![ctx.account(a)?],
        None => ctx.catalog.reader()?.accounts()?,
    };
    let mut out = Vec::new();
    for a in &accounts {
        let r = ctx.catalog.reader()?;
        let counts = r.download_counts(a.id)?;
        let only = r.vault_only_of_account(a.id)?;
        let trash = r.trash(a.id, 100_000)?.len();
        let now = icv_catalog::time::now_ms();
        let mirror = r.mirror_summary(a.id, a.policy.mirror_before(now).unwrap_or(now))?;
        let runs = r.sync_runs(a.id, None, 1)?;
        let libraries = r.libraries(a.id)?;
        out.push(serde_json::json!({
            "account": a.id,
            "name": a.display_name,
            "status": a.status.as_str(),
            "status_detail": a.status_detail,
            "last_success_at": a.last_success_at,
            "libraries": libraries.iter().map(|l| serde_json::json!({
                "id": l.id, "kind": l.kind.as_str(), "database": l.database.as_str(),
                "has_token": l.sync_token.is_some(), "listing_unfinished": l.enumerating,
                "full_listing_at": l.full_sync_at, "removed": l.removed_at.is_some(),
            })).collect::<Vec<_>>(),
            "files": counts,
            "policy": a.policy,
            "only_in_vault": { "items": only.items, "bytes": only.bytes },
            "trash": trash,
            "mirror": (a.policy.mode == icv_catalog::VaultMode::Mirror).then_some(&mirror),
            "last_run": runs.first().map(|run| serde_json::json!({
                "id": run.id, "kind": run.kind.as_str(), "status": run.status.as_str(),
                "started_at": run.started_at, "finished_at": run.finished_at, "error": run.error,
            })),
        }));
    }
    print(ctx, &out, || {
        out.iter()
            .zip(&accounts)
            .map(|(v, a)| {
                let f = &v["files"];
                format!(
                    "account {} ({}): {}, last success {}\n  files: {} verified, {} written, {} pending, {} failed, {} skipped, {} removed\n  vault: {} mode; {} photos only here ({} bytes); {} in the trash (purged after {} days){}\n  last run: {}",
                    a.id.get(),
                    a.display_name,
                    a.status.as_str(),
                    when(a.last_success_at),
                    f["verified"], f["downloaded"], f["pending"], f["failed"], f["skipped"], f["removed"],
                    a.policy.mode.as_str(),
                    v["only_in_vault"]["items"],
                    v["only_in_vault"]["bytes"],
                    v["trash"],
                    a.policy.trash_days,
                    if a.deletions_held_at.is_some() {
                        format!("; {} deletions wait for confirmation", v["mirror"]["due"])
                    } else {
                        String::new()
                    },
                    v["last_run"].as_object().map(|r| format!("{} {}", r["kind"].as_str().unwrap_or(""), r["status"].as_str().unwrap_or(""))).unwrap_or_else(|| "none".into()),
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(0)
}

pub fn sync_report(ctx: &Ctx, a: &Account, r: &SyncReport, show_paths: bool) {
    if ctx.json {
        let mut v = serde_json::to_value(r).unwrap_or_default();
        if !show_paths && let Some(p) = v.pointer_mut("/dry_run/sample_paths") {
            *p = serde_json::json!([]);
        }
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return;
    }
    let t = r.totals();
    println!(
        "account {} ({}): {} in {:.1} s{}",
        a.id.get(),
        a.display_name,
        r.status.as_str(),
        r.elapsed_ms as f64 / 1000.0,
        r.error
            .as_deref()
            .map(|e| format!(" - {e}"))
            .unwrap_or_default()
    );
    for l in &r.libraries {
        println!(
            "  library {} ({}, {}): {:?}{}, {} pages, {} records ({} of other types)",
            l.library.get(),
            l.kind.as_str(),
            l.database.as_str(),
            l.walk,
            if l.token_rejected {
                " after a refused token"
            } else {
                ""
            },
            l.pages,
            l.records,
            l.ignored
        );
    }
    println!(
        "  items: {} new, {} changed, {} unchanged; left iCloud {} to Recently Deleted and {} for good (kept here), {} back in iCloud, {} already gone when first seen; {} masters, {} albums, {} memberships",
        t.assets_new,
        t.assets_changed,
        t.assets_unchanged,
        t.assets_trashed,
        t.assets_gone,
        t.assets_restored,
        t.assets_skipped_gone,
        t.masters,
        t.albums,
        t.memberships
    );
    let (relations, albums) = r.libraries.iter().fold((0, 0), |(a, b), l| {
        (a + l.relations_removed, b + l.albums_removed)
    });
    if relations + albums > 0 {
        println!("  albums: {relations} photos left an album, {albums} albums removed");
    }
    let d = &r.downloads;
    println!(
        "  files: {} downloaded ({} bytes), {} resumed, {} adopted, {} failed, {} skipped by the filter; checksum verified {}, not verifiable {}",
        d.files,
        d.bytes,
        d.resumed,
        d.adopted,
        d.failed,
        d.skipped_by_filter,
        d.checksum_verified,
        d.checksum_unknown
    );
    let x = &r.deletions;
    if x.due_for_mirror > 0 || x.mirrored > 0 || x.awaiting_confirmation {
        println!(
            "  mirror: {} due, {} moved to the trash{}",
            x.due_for_mirror,
            x.mirrored,
            if x.awaiting_confirmation {
                ", waiting for confirmation"
            } else {
                ""
            }
        );
    }
    if x.purged > 0 {
        println!(
            "  trash: {} purged after their time, {} files erased",
            x.purged, x.files_removed
        );
    }
    let q = &r.requests;
    println!(
        "  requests: {} ({}), statuses {}",
        q.total,
        q.by_step
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", "),
        q.by_status
            .iter()
            .map(|(k, v)| format!("{k}x{v}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    if let Some(m) = &r.media {
        println!(
            "  media: {} items planned, {} of Apple's renditions used, {} jobs queued",
            m.assets_planned, m.apple_derivatives, m.jobs_queued
        );
    }
    if let Some(e) = &r.media_error {
        println!("  media: planning failed ({e}); the next run tries again");
    }
    if let Some(p) = &r.dry_run {
        println!(
            "  dry run: {} records; items {} new ({} already deleted), {} changed, {} unchanged; {} would leave iCloud (kept here); {} files to download ({} bytes), {} already queued",
            p.records,
            p.assets_new,
            p.new_in_deleted_states,
            p.assets_changed,
            p.assets_unchanged,
            p.leaving_icloud,
            p.files_to_download,
            p.bytes_to_download,
            p.already_pending
        );
        if show_paths {
            for s in &p.sample_paths {
                println!("    {s}");
            }
        }
    }
}

fn state(s: IcloudState) -> &'static str {
    match s {
        IcloudState::Present => "in iCloud",
        IcloudState::RecentlyDeleted => "in iCloud's Recently Deleted",
        IcloudState::Gone => "gone from iCloud",
    }
}

/// The trash, by asset id (record names only with `--json`).
pub fn trash(a: &Account, items: &[TrashItem]) -> String {
    let mut out = vec![format!(
        "{} photos in the trash of account {} (purged {} days after they were put there)",
        items.len(),
        a.id.get(),
        a.policy.trash_days
    )];
    for t in items {
        out.push(format!(
            "  {:>8}  {} {}, {}",
            t.asset.get(),
            t.reason.as_str(),
            when(Some(t.trashed_at)),
            state(t.icloud_state)
        ));
    }
    out.join("\n")
}

/// Photos that left iCloud recently.
pub fn left_icloud(items: &[(AssetId, String, i64, IcloudState)], days: u32) -> String {
    let mut out = vec![format!(
        "{} photos left iCloud in the last {days} days (kept here)",
        items.len()
    )];
    for (id, _, at, s) in items {
        out.push(format!(
            "  {:>8}  {}, {}",
            id.get(),
            when(Some(*at)),
            state(*s)
        ));
    }
    out.join("\n")
}
