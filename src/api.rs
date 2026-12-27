//! L'API de l'interface : les équipements, le scan et les plages, les switchs, la topologie et le
//! plan multicast. Tout demande `network.access` ; chaque geste, son droit (`strata-app.toml`).
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    net::Ipv4Addr,
    sync::Arc,
};

use crate::{
    blocking, core,
    inventory::{self, Addr, Device, Flags, Inventory, Mode, Range},
    multicast, names,
    plan::{self, SeenGroup},
    switches::{now_ms, Role, Secret, Side, SwState, SwitchDef},
    topology,
    user::User,
    ApiResult, App, ONLINE,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/devices", get(devices).post(create_device))
        .route(
            "/api/devices/{id}",
            put(update_device).delete(delete_device),
        )
        .route("/api/devices/remove", post(remove_devices))
        .route("/api/scan", post(scan))
        .route("/api/ranges", post(put_range))
        .route("/api/ranges/remove", post(remove_range))
        .route("/api/dhcp/{format}", get(dhcp))
        .route("/api/switches", get(switches).post(create_switch))
        .route("/api/switches/test", post(test_switch))
        .route(
            "/api/switches/{id}",
            get(switch).put(update_switch).delete(delete_switch),
        )
        .route("/api/switches/{id}/port", get(port).post(set_port))
        .route("/api/switches/{id}/config", get(switch_config))
        .route("/api/switches/{id}/st2110", get(switch_2110))
        .route("/api/switches/{id}/ptp", get(switch_ptp))
        .route("/api/topology", get(topo))
        .route("/api/convention", get(get_convention).post(set_convention))
        .route("/api/multicast", get(mcast))
        .route("/api/multicast/preview", get(preview))
        .route("/api/multicast/emitters", post(add_emitter))
        .route(
            "/api/multicast/emitters/{device}",
            put(edit_emitter).delete(drop_emitter),
        )
        .route(
            "/api/multicast/emitters/{device}/flows/{n}",
            put(put_flow).delete(delete_flow),
        )
        .route(
            "/api/multicast/emitters/{device}/flows/{n}/{slot}",
            put(put_addr),
        )
        .route(
            "/api/multicast/emitters/{device}/convention",
            post(to_convention),
        )
        .route("/api/multicast/flows", post(add_flows))
        .route("/api/multicast/fix", post(fix))
        .route("/api/multicast/plan.csv", get(csv))
}

fn err(code: StatusCode, m: impl Into<String>) -> (StatusCode, String) {
    (code, m.into())
}

fn see(s: &App, me: &User) -> ApiResult<()> {
    if s.access(me) {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "no access to Network"))
    }
}

/// Le droit d'un geste, en plus de l'accès.
fn need(s: &App, me: &User, right: &str) -> ApiResult<()> {
    see(s, me)?;
    if me.can(right) {
        return Ok(());
    }
    Err(err(
        StatusCode::FORBIDDEN,
        match right {
            "network.switches" | "network.switches.view" | "network.ports" => "you cannot change the switches",
            "network.export" => "you are not allowed to do this",
            _ => "you cannot change the devices",
        },
    ))
}

fn io(e: std::io::Error) -> (StatusCode, String) {
    err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

/// Le nom d'un port retenu (`leaf-a1:Eth1/7` → `Leaf A1 · Eth1/7`).
fn at_name(at: &str, names: &HashMap<String, String>) -> String {
    match at.split_once(':') {
        Some((sw, p)) => format!(
            "{} · {p}",
            names.get(sw).cloned().unwrap_or_else(|| sw.to_string())
        ),
        None => String::new(),
    }
}

fn switch_names(s: &App) -> HashMap<String, String> {
    s.sw.defs
        .read()
        .unwrap()
        .iter()
        .map(|d| (d.id.clone(), d.name.clone()))
        .collect()
}

/// Un équipement pour l'interface : ses adresses dans l'ordre des IP, chacune avec sa plage, son
/// état et le switch du bail DHCP vu.
fn device_view(inv: &Inventory, d: &Device, f: &Flags, names: &HashMap<String, String>) -> Value {
    let mut order: Vec<usize> = (0..d.addrs.len()).collect();
    order.sort_by_key(|&k| inventory::ip_num(d.addrs[k].shown()).unwrap_or(u32::MAX));
    let addrs: Vec<Value> = order
        .into_iter()
        .map(|k| {
            let i = &d.addrs[k];
            json!({ "range": inv.key(i), "mac": i.mac, "ip": i.ip, "want": i.want, "seen": i.seen, "at": at_name(&i.at, names), "mode": i.mode, "reserve": i.reserve,
                    "cell": f.cells.get(k).copied().unwrap_or(inventory::Cell::None), "by": f.by.get(k).cloned().unwrap_or_default() })
        })
        .collect();
    let auto = match names::pick("", &d.found) {
        (n, Some(src)) => json!({ "name": n, "src": src }),
        _ => Value::Null,
    };
    json!({
        "id": d.id,
        "name": d.name,
        "auto": auto,
        "kind": if d.kind.is_empty() { "q" } else { d.kind.as_str() },
        "vendor": Inventory::vendor(d),
        "mac": d.mac(),
        "st2110": d.st2110,
        "id2110": d.id2110,
        "manual": d.manual,
        "known": d.known,
        "seen": d.seen(),
        "first": d.first,
        "online": f.online,
        "nofix": f.nofix,
        "dhcp": f.dhcp,
        "conflict": f.conflict,
        "with": f.with,
        "absent": f.absent,
        "addrs": addrs,
        "flows": d.mcast.len() + d.extras.len(),
        "ports": d.ports,
    })
}

/// Un équipement à choisir (Multicast) : de quoi le chercher.
fn pick_view(d: &Device) -> Value {
    let mut ips: Vec<&str> = d
        .addrs
        .iter()
        .map(|a| a.shown())
        .filter(|s| !s.is_empty())
        .collect();
    ips.sort_by_key(|s| inventory::ip_num(s));
    ips.dedup();
    json!({ "id": d.id, "name": d.title(), "mac": d.mac(), "ip": d.first_ip(), "ips": ips, "vendor": Inventory::vendor(d),
            "kind": if d.kind.is_empty() { "q" } else { d.kind.as_str() }, "id2110": if d.st2110 { d.id2110 } else { 0 } })
}

/// Des intervalles d'IP libres : `[première, dernière]` (la même pour une IP seule).
fn gaps_view(g: &[inventory::Gap]) -> Value {
    g.iter()
        .map(|(a, b)| {
            json!([
                Ipv4Addr::from(*a).to_string(),
                Ipv4Addr::from(*b).to_string()
            ])
        })
        .collect()
}

async fn devices(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    if s.nets.read().unwrap().is_empty() {
        let s2 = s.clone();
        blocking(move || s2.refresh_nets()).await?;
    }
    let names = switch_names(&s);
    let leases = s.leases();
    let inv = s.inv.read().unwrap();
    let flags = inv.flags(now_ms(), ONLINE, &leases);
    let list: Vec<Value> = inv
        .devices
        .iter()
        .map(|d| device_view(&inv, d, &flags[&d.id], &names))
        .collect();
    // Les plages : celles des cartes du serveur, et les autres connues qui ont des adresses.
    let here = s.nets.read().unwrap().clone();
    let used: BTreeSet<String> = inv
        .devices
        .iter()
        .flat_map(|d| d.addrs.iter().map(|a| inv.key(a)))
        .collect();
    // Les IP libres de chaque plage (ni vues, ni déclarées, ni au serveur), en intervalles.
    let own: Vec<Ipv4Addr> = here.iter().map(|n| n.ip).collect();
    let mut free = inv.free(&own);
    let ranges: Vec<Value> = inv
        .ranges
        .iter()
        .filter_map(|r| {
            let cidr = r.cidr();
            let me = here.iter().find(|n| n.range().cidr() == cidr);
            (me.is_some() || used.contains(&cidr) || r.manual || r.st2110).then(|| {
                let gaps = free.remove(&cidr).unwrap_or_default();
                json!({ "cidr": cidr, "iface": r.iface, "ip": me.map(|n| n.ip.to_string()), "here": me.is_some(),
                        "name": r.name, "manual": r.manual, "st2110": r.st2110, "size": r.size(),
                        "free": inventory::gaps_len(&gaps), "gaps": gaps_view(&gaps) })
            })
        })
        .collect();
    Ok(Json(json!({
        "ranges": ranges,
        "devices": list,
        "scanning": s.scanning.load(std::sync::atomic::Ordering::SeqCst),
        "scanned": inv.scanned,
        "dhcp": inv.reservations().len(),
        "now": now_ms(),
    })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RangeIn {
    /// La plage modifiée (sa clé) ; absente : une nouvelle.
    was: Option<String>,
    /// `10.0.0.0/24`, `10.0.0.100-10.0.0.199` ou `10.0.0.100-199` (une plage vue sur une carte du
    /// serveur garde la sienne).
    range: String,
    name: String,
    st2110: bool,
}

/// Crée ou modifie une plage (son nom, ST 2110 ; une plage créée à la main, aussi ses adresses).
/// Une plage ST 2110 rend ST 2110 les équipements qui y ont une adresse.
fn set_range(inv: &mut Inventory, b: RangeIn) -> Result<String, (StatusCode, String)> {
    let at = match &b.was {
        Some(k) => Some(
            inv.ranges
                .iter()
                .position(|r| &r.cidr() == k)
                .ok_or_else(|| err(StatusCode::NOT_FOUND, format!("no range {k}")))?,
        ),
        None => None,
    };
    let mut r = match at {
        Some(k) if !inv.ranges[k].manual => inv.ranges[k].clone(),
        _ => {
            let mut r = Range::parse(&b.range)
                .ok_or_else(|| err(StatusCode::BAD_REQUEST, format!("bad range {}", b.range.trim())))?;
            if r.size() > 1 << 16 {
                return Err(err(StatusCode::BAD_REQUEST, "range too large (65536 addresses at most)"));
            }
            r.manual = true;
            if let Some(k) = at {
                r.iface = inv.ranges[k].iface.clone();
            }
            r
        }
    };
    let key = r.cidr();
    if inv
        .ranges
        .iter()
        .enumerate()
        .any(|(k, x)| Some(k) != at && x.cidr() == key)
    {
        return Err(err(StatusCode::CONFLICT, format!("range {key} already exists")));
    }
    r.name = b.name.trim().to_string();
    r.st2110 = b.st2110;
    match at {
        Some(k) => inv.ranges[k] = r,
        None => inv.ranges.push(r),
    }
    inv.learn_ranges(&[]);
    inv.mark_2110();
    Ok(key)
}

async fn put_range(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<RangeIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.ranges")?;
    let key = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        set_range(&mut inv, b)?
    };
    s.save_inv();
    Ok(Json(json!({ "ok": true, "range": key })))
}

#[derive(Deserialize)]
struct RangeKey {
    range: String,
}

/// Retire une plage créée à la main (les équipements restent).
async fn remove_range(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<RangeKey>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.ranges")?;
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let k = inv
            .ranges
            .iter()
            .position(|r| r.cidr() == b.range)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, format!("no range {}", b.range)))?;
        if !inv.ranges[k].manual {
            return Err(err(StatusCode::BAD_REQUEST, "only a range made by hand can be removed"));
        }
        inv.ranges.remove(k);
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

async fn scan(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.scan")?;
    let s2 = s.clone();
    tokio::spawn(blocking(move || s2.scan_now()));
    Ok(Json(json!({ "ok": true })))
}

/// Les types d'équipements (web/src/ui.tsx, KINDS : les mêmes, par famille).
const KINDS: &[&str] = &[
    "sw", "rtr", "fw", "ap", // réseau
    "cam", "ptz", "ccu", "mix", "mon", "disp", "gw", "card", "conv", "enc", "dec", "rec", // vidéo
    "aud", "aif", "icom", // audio
    "clk", "sync", // synchro
    "srv", "pc", "nas", "kvm", "prt", "tel", "ups", // informatique
    "ctl", "tally", "other", "q", // autre
];

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct DeviceIn {
    name: String,
    kind: String,
    mac: String,
    st2110: bool,
    id2110: u32,
    /// Ses lignes d'IP : celles qu'il avait (reconnues par leur MAC, IP vue et IP voulue d'avant)
    /// et les nouvelles.
    addrs: Vec<AddrIn>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
struct AddrIn {
    /// La MAC et l'IP vue de la ligne (telles que reçues ; "" : nouvelle ligne).
    mac: String,
    ip: String,
    /// L'IP voulue telle que reçue.
    was: String,
    /// L'IP fixe voulue ("" : aucune).
    want: String,
    /// Le badge : auto, fixed, dhcp (DHCP : sans IP fixe).
    mode: Mode,
    /// L'IP fixe par une réservation DHCP.
    reserve: bool,
}

/// L'ID d'émetteur d'un équipement (0 : pas un émetteur).
fn emitter_id(d: &Device) -> u32 {
    if d.st2110 {
        d.id2110
    } else {
        0
    }
}

/// L'émetteur du Core (ses flux envoyés), quand le Core répond.
type CoreEm<'a> = Option<&'a multicast::Emitter>;

/// L'ID d'un autre émetteur (le Core compris) que ces ID recouvrent.
fn id_taken(
    inv: &Inventory,
    core: CoreEm,
    me: &str,
    ids: std::ops::RangeInclusive<u32>,
) -> Option<u32> {
    let plan = plan::emitters(inv, core);
    ids.into_iter().find(|id| {
        plan.iter()
            .any(|e| e.key != me && e.reserved().contains(id))
    })
}

fn apply(d: &mut Device, b: DeviceIn, inv: &Inventory, core: CoreEm) -> Result<(), String> {
    for a in &b.addrs {
        let ip = a.want.trim();
        if !ip.is_empty() && ip.parse::<Ipv4Addr>().is_err() {
            return Err(format!("bad address {ip}"));
        }
    }
    if b.st2110 && b.id2110 > 254 {
        return Err("the ID goes from 1 to 254".into());
    }
    if b.st2110 && b.id2110 > 0 {
        let mut e = plan::emitter_of(d);
        e.id = b.id2110;
        if let Some(id) = id_taken(inv, core, &d.id, e.reserved()) {
            return Err(format!("ID {id} already taken"));
        }
    }
    let mac = b.mac.trim();
    let mac = if mac.is_empty() {
        None
    } else {
        Some(crate::nxos::mac(mac).ok_or_else(|| format!("bad MAC {mac}"))?)
    };
    d.name = b.name.trim().to_string();
    d.kind = if KINDS.contains(&b.kind.as_str()) {
        b.kind
    } else {
        "q".into()
    };
    d.st2110 = b.st2110;
    d.id2110 = if b.st2110 { b.id2110 } else { 0 };
    d.known = true;
    // Chaque ligne reçue : l'adresse qu'elle était, sinon une nouvelle. Les adresses absentes
    // de la liste restent telles quelles (le scan a pu en ajouter entre-temps).
    let mut used = vec![false; d.addrs.len()];
    for a in b.addrs {
        let want = a.want.trim().to_string();
        let k = (0..d.addrs.len()).find(|&k| {
            let x = &d.addrs[k];
            !used[k] && x.mac == a.mac && x.ip == a.ip && x.want == a.was
        });
        match k {
            Some(k) => {
                used[k] = true;
                d.addrs[k].reserve = a.reserve && !want.is_empty();
                d.addrs[k].want = want;
                d.addrs[k].mode = a.mode;
            }
            None if !want.is_empty() => {
                d.addrs.push(Addr {
                    reserve: a.reserve,
                    want,
                    mode: a.mode,
                    ..Addr::default()
                });
                used.push(true);
            }
            None => {}
        }
    }
    // La MAC d'un équipement jamais vu : celle de ses adresses.
    if let Some(m) = mac {
        if d.seen() == 0 {
            if d.addrs.is_empty() {
                d.addrs.push(Addr::default());
            }
            for a in d.addrs.iter_mut() {
                a.mac = m.clone();
            }
        }
    }
    d.addrs.retain(|a| !a.is_empty());
    Ok(())
}

async fn create_device(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<DeviceIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.manage")?;
    let id = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let mut d = Device {
            id: inventory::new_id(),
            manual: true,
            first: now_ms(),
            ..Device::default()
        };
        let core = s.core_emitter(&inv);
        apply(&mut d, b, &inv, core.as_ref()).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
        // Un ID en fait un émetteur du plan.
        if emitter_id(&d) > 0 {
            need(&s, &me, "network.multicast")?;
        }
        if let Some(m) = Some(d.mac().to_string()).filter(|m| !m.is_empty()) {
            if inv
                .devices
                .iter()
                .any(|x| x.addrs.iter().any(|i| i.mac == m))
            {
                return Err(err(StatusCode::CONFLICT, "this MAC is already known"));
            }
        }
        let id = d.id.clone();
        inv.devices.push(d);
        inv.mark_2110();
        id
    };
    s.save_inv();
    tracing::info!("device {id} added by {}", me.name);
    Ok(Json(json!({ "id": id })))
}

async fn update_device(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
    Json(b): Json<DeviceIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.manage")?;
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let i = inv
            .devices
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        let mut d = inv.devices[i].clone();
        let core = s.core_emitter(&inv);
        apply(&mut d, b, &inv, core.as_ref()).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
        // Un autre ID change son émetteur, et ses adresses dans le plan.
        if emitter_id(&d) != emitter_id(&inv.devices[i]) {
            need(&s, &me, "network.multicast")?;
        }
        inv.devices[i] = d;
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RemoveIn {
    ids: Vec<String>,
    /// Retirer aussi leurs flux du plan multicast.
    flows: bool,
}

/// Retire des équipements ; refusé (409) si l'un a des flux et `flows` n'est pas demandé.
fn remove_ids(s: &App, me: &User, b: RemoveIn) -> ApiResult<Json<Value>> {
    need(s, me, "network.delete")?;
    let n = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        inv.remove(&b.ids, b.flows).map_err(|e| {
            let code = if e == "no such device" {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::CONFLICT
            };
            err(code, e)
        })?
    };
    s.save_inv();
    tracing::info!("{n} device(s) removed by {}: {}", me.name, b.ids.join(", "));
    Ok(Json(json!({ "removed": n })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DeleteQuery {
    flows: Option<String>,
}

async fn delete_device(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
    Query(q): Query<DeleteQuery>,
) -> ApiResult<Json<Value>> {
    let flows = q.flows.is_some_and(|f| f == "1" || f == "true");
    remove_ids(
        &s,
        &me,
        RemoveIn {
            ids: vec![id],
            flows,
        },
    )
}

async fn remove_devices(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<RemoveIn>,
) -> ApiResult<Json<Value>> {
    remove_ids(&s, &me, b)
}

/// Les réservations DHCP, pour dnsmasq ou ISC dhcpd.
async fn dhcp(
    State(s): State<Arc<App>>,
    me: User,
    Path(format): Path<String>,
) -> ApiResult<Response> {
    need(&s, &me, "network.export")?;
    let r = s.inv.read().unwrap().reservations();
    let (body, file) = match format.as_str() {
        "dnsmasq" => (inventory::dnsmasq(&r), "strata-network-dnsmasq.conf"),
        "isc" => (inventory::isc(&r), "strata-network-dhcpd.conf"),
        _ => return Err(err(StatusCode::NOT_FOUND, "dnsmasq or isc")),
    };
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "text/plain; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file}\""),
            ),
        ],
        body,
    )
        .into_response())
}

// ---------- Switchs ----------

fn ptp_view(st: &SwState) -> Value {
    let slave = st.ptp.ports.iter().any(|(_, s)| s == "Slave");
    let locked = slave && st.ptp.offset_ns.is_some_and(|o| o.abs() < 1000.0);
    json!({ "status": st.ptp.status, "clock": st.ptp.clock, "domain": st.ptp.domain, "grandmaster": st.ptp.grandmaster, "slave": slave, "locked": locked,
            "offset": st.ptp.offset_ns, "delay": st.ptp.delay_ns, "ports": st.ptp.ports.len(),
            "unread": st.unread.iter().filter(|(c, _)| c.starts_with("show ptp")).map(|(c, w)| format!("{c}: {w}")).collect::<Vec<_>>() })
}

fn switch_view(def: &SwitchDef, st: Option<&SwState>, has_secret: bool) -> Value {
    let empty = SwState::default();
    let st = st.unwrap_or(&empty);
    let groups: BTreeSet<Ipv4Addr> = st.groups.iter().map(|g| g.group).collect();
    json!({
        "id": def.id, "name": def.name, "host": def.host, "port": def.port, "user": def.user, "net": def.net, "role": def.role,
        "hasSecret": has_secret,
        "tone": st.tone(),
        "at": st.at, "reachable": st.reachable, "error": st.error,
        "model": st.version.model, "os": st.version.os, "hostname": st.version.hostname, "uptime": st.version.uptime,
        "cpu": st.cpu, "mem": st.mem, "temp": st.temp,
        "active": st.ports.iter().filter(|p| p.up).count(),
        "total": st.ports.len(),
        "inBps": st.ports.iter().map(|p| p.in_bps).sum::<u64>(),
        "groups": groups.len(),
        "ptp": ptp_view(st),
    })
}

async fn switches(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let defs = s.sw.defs.read().unwrap().clone();
    let states = s.sw.states.read().unwrap();
    let list: Vec<Value> = defs
        .iter()
        .map(|d| switch_view(d, states.get(&d.id), s.sw.has_secret(&d.id)))
        .collect();
    Ok(Json(json!({ "switches": list, "demo": s.demo.is_some() })))
}

/// Le plan, en émetteurs.
fn plan_of(s: &App) -> Vec<multicast::Emitter> {
    let inv = s.inv.read().unwrap();
    plan::emitters(&inv, s.core_emitter(&inv).as_ref())
}

async fn switch(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let defs = s.sw.defs.read().unwrap().clone();
    let def = defs
        .iter()
        .find(|d| d.id == id)
        .cloned()
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such switch"))?;
    let plan = plan_of(&s);
    let conv = s.convention();
    // Les adresses des flux envoyés du Core (même saisies à la main) : leur émetteur.
    let core_named: HashMap<Ipv4Addr, Value> = s
        .core_conv()
        .map(|cc| {
            let name = plan
                .iter()
                .find(|e| e.id == cc.convention.core && s.is_core_key(&e.key))
                .map_or("Strata".to_string(), |e| e.name.clone());
            cc.addresses()
                .into_iter()
                .map(|(ip, f, x)| (ip, json!({ "name": name, "part": x.part, "n": f.n, "slot": x.slot })))
                .collect()
        })
        .unwrap_or_default();
    // Les noms des équipements, par MAC.
    let (by_mac, by_ip) = {
        let inv = s.inv.read().unwrap();
        let mut m: HashMap<String, String> = HashMap::new();
        let mut ips: HashMap<String, String> = HashMap::new();
        for d in &inv.devices {
            let name = d.title();
            for i in &d.addrs {
                if !i.mac.is_empty() {
                    m.insert(i.mac.clone(), name.clone());
                }
                if !i.ip.is_empty() {
                    ips.insert(i.ip.clone(), name.clone());
                }
            }
        }
        (m, ips)
    };
    let states = s.sw.states.read().unwrap();
    let empty = SwState::default();
    let st = states.get(&id).unwrap_or(&empty);
    let ports: Vec<Value> = st
        .ports
        .iter()
        .map(|p| {
            let n = st.lldp.iter().find(|n| n.local == p.name);
            let device = match n {
                Some(n) => defs
                    .iter()
                    .find(|d| {
                        (n.mgmt.is_some() && n.mgmt == d.host.parse().ok())
                            || states.get(&d.id).is_some_and(|x| {
                                !x.version.hostname.is_empty() && x.version.hostname == n.name
                            })
                    })
                    .map(|d| d.name.clone())
                    .or_else(|| crate::nxos::mac(&n.chassis).and_then(|m| by_mac.get(&m).cloned()))
                    .or_else(|| n.mgmt.and_then(|ip| by_ip.get(&ip.to_string()).cloned()))
                    .unwrap_or_else(|| n.name.clone()),
                None => {
                    let mut names: Vec<&String> = st
                        .macs
                        .iter()
                        .filter(|m| m.port == p.name)
                        .filter_map(|m| by_mac.get(&m.mac))
                        .collect();
                    names.sort();
                    names.dedup();
                    match names.len() {
                        0 => String::new(),
                        1 => names[0].clone(),
                        k => format!("{} +{}", names[0], k - 1),
                    }
                }
            };
            let mut v = serde_json::to_value(p).unwrap_or_default();
            v["device"] = json!(device);
            v["load"] = json!(p.load());
            v
        })
        .collect();
    let groups: Vec<Value> = st
        .groups
        .iter()
        .map(|g| {
            let flow = core_named
                .get(&g.group)
                .cloned()
                .or_else(|| {
                    multicast::find(&conv, &plan, g.group).map(
                        |(e, x)| json!({ "name": e.name, "part": x.part, "n": x.flow, "slot": x.slot }),
                    )
                });
            json!({ "group": g.group, "vlan": g.vlan, "source": g.source, "iif": g.iif, "ports": g.ports, "flow": flow,
                    "convention": conv.parse(g.group).is_ok() })
        })
        .collect();
    let mut v = switch_view(&def, Some(st), s.sw.has_secret(&id));
    v["ports"] = json!(ports);
    v["mcast"] = json!(groups);
    v["log"] = json!(st.log);
    v["vlans"] = json!(st.vlans);
    // La façade : celle du modèle reconnu (catalogue), sinon bâtie d'après les ports.
    let eth: Vec<(String, u64)> = st.ports.iter().map(|p| (p.name.clone(), p.speed)).collect();
    v["faceplate"] = json!(crate::faceplate::of(&[&st.version.model], &eth));
    v["ptpPorts"] = json!(st.ptp.ports);
    v["st2110"] = json!(is_2110(&s, &def));
    Ok(Json(v))
}

/// Un switch ST 2110 : sur un réseau média (A ou B), ou dans une plage ST 2110.
fn is_2110(s: &App, def: &crate::switches::SwitchDef) -> bool {
    def.net != crate::switches::Side::Other || {
        let inv = s.inv.read().unwrap();
        inventory::range_in(&inv.ranges, &def.host).is_some_and(|r| r.st2110)
    }
}

/// Le résumé ST 2110 d'un switch et ses vérifications ; la configuration lue à la demande (avec
/// le droit de la voir), sinon d'après l'état seul.
async fn switch_2110(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let defs = s.sw.defs.read().unwrap().clone();
    let def = defs
        .iter()
        .find(|d| d.id == id)
        .cloned()
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such switch"))?;
    let cfg = if me.can("network.switches.view") {
        s.sw.config(&id).await.ok().map(|t| crate::st2110::conf(&t))
    } else {
        None
    };
    let states = s.sw.states.read().unwrap();
    let peers: Vec<crate::st2110::Peer> = defs
        .iter()
        .filter(|d| d.id != id)
        .map(|d| crate::st2110::Peer {
            names: vec![
                d.name.clone(),
                d.host.clone(),
                states.get(&d.id).map(|x| x.version.hostname.clone()).unwrap_or_default(),
            ],
            side: d.net,
        })
        .collect();
    let empty = SwState::default();
    let st = states.get(&id).unwrap_or(&empty);
    let mut v = crate::st2110::view(st, def.net, cfg.as_ref(), &peers);
    v["at"] = json!(now_ms());
    Ok(Json(v))
}

/// L'onglet PTP d'un switch : horloge, grandmaster, historique, ports, A et B, contrôles.
async fn switch_ptp(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let defs = s.sw.defs.read().unwrap().clone();
    let def = defs
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such switch"))?;
    let states = s.sw.states.read().unwrap();
    let peers: Vec<crate::ptp::Peer> = defs
        .iter()
        .map(|d| crate::ptp::Peer {
            id: &d.id,
            name: &d.name,
            side: d.net,
            st: states.get(&d.id),
        })
        .collect();
    let empty = SwState::default();
    let st = states.get(&id).unwrap_or(&empty);
    Ok(Json(crate::ptp::view(st, def.net, &peers, now_ms())))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct SwitchIn {
    id: String,
    name: String,
    host: String,
    port: u16,
    user: String,
    net: Option<Side>,
    role: Role,
    /// Un mot de passe ou une clé privée ; vide : garder ceux d'avant.
    secret: String,
}

impl SwitchIn {
    fn def(&self, id: String) -> Result<SwitchDef, String> {
        let host = self.host.trim();
        if self.name.trim().is_empty() {
            return Err("a switch needs a name".into());
        }
        if host.is_empty() || host.contains(char::is_whitespace) {
            return Err("a switch needs an address".into());
        }
        if self.user.trim().is_empty() {
            return Err("a switch needs a user".into());
        }
        Ok(SwitchDef {
            id,
            name: self.name.trim().into(),
            host: host.into(),
            port: if self.port == 0 { 22 } else { self.port },
            user: self.user.trim().into(),
            net: self.net.unwrap_or_default(),
            role: self.role,
        })
    }

    fn secret(&self) -> Option<Secret> {
        let t = self.secret.trim();
        if t.is_empty() {
            None
        } else if t.contains("-----BEGIN") {
            Some(Secret {
                key: t.into(),
                ..Secret::default()
            })
        } else {
            Some(Secret {
                password: self.secret.clone(),
                ..Secret::default()
            })
        }
    }
}

async fn create_switch(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<SwitchIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.switches")?;
    let def = b
        .def(inventory::new_id())
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let id = def.id.clone();
    s.sw.put(def, b.secret()).map_err(io)?;
    tracing::info!("switch {} added by {}", b.name.trim(), me.name);
    Ok(Json(json!({ "id": id })))
}

async fn update_switch(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
    Json(b): Json<SwitchIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.switches")?;
    if !s.sw.defs.read().unwrap().iter().any(|d| d.id == id) {
        return Err(err(StatusCode::NOT_FOUND, "no such switch"));
    }
    let def = b.def(id).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    s.sw.put(def, b.secret()).map_err(io)?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_switch(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.switches")?;
    if !s.sw.remove(&id).map_err(io)? {
        return Err(err(StatusCode::NOT_FOUND, "no such switch"));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn test_switch(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<SwitchIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.switches")?;
    let def = b
        .def(b.id.clone())
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    if b.secret().is_none() && !s.sw.has_secret(&def.id) {
        return Err(err(StatusCode::BAD_REQUEST, "a password or a key"));
    }
    match s.sw.test(&def, b.secret()).await {
        Ok(v) => Ok(Json(
            json!({ "ok": true, "model": v.model, "os": v.os, "hostname": v.hostname }),
        )),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e }))),
    }
}

/// La configuration en cours d'un switch, sans ses secrets (lue à la demande).
async fn switch_config(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.switches.view")?;
    let text = s.sw.config(&id).await.map_err(|e| {
        let code = if e == "no such switch" {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_GATEWAY
        };
        err(code, e)
    })?;
    Ok(Json(json!({ "text": text, "at": now_ms() })))
}

#[derive(Deserialize)]
struct PortQ {
    name: String,
}

async fn port(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
    Query(q): Query<PortQ>,
) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    // La configuration du port, lue à la demande (null : le switch ne la donne pas).
    let cfg = match s.sw.port_config(&id, &q.name).await {
        Ok(c) => json!(c),
        Err(e) => {
            tracing::debug!("port config {id} {}: {e}", q.name);
            Value::Null
        }
    };
    let states = s.sw.states.read().unwrap();
    let st = states
        .get(&id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such switch"))?;
    let lldp = st.lldp.iter().find(|n| n.local == q.name);
    let hist: Vec<[u64; 3]> = st
        .hist
        .get(&q.name)
        .map(|h| h.iter().map(|(t, i, o)| [*t, *i, *o]).collect())
        .unwrap_or_default();
    let groups: Vec<Ipv4Addr> = st
        .groups
        .iter()
        .filter(|g| g.ports.contains(&q.name) || g.iif == q.name)
        .map(|g| g.group)
        .collect();
    Ok(Json(json!({ "history": hist, "groups": groups, "config": cfg, "lldp": lldp })))
}

#[derive(Deserialize)]
struct PortSet {
    name: String,
    on: bool,
}

async fn set_port(
    State(s): State<Arc<App>>,
    me: User,
    Path(id): Path<String>,
    Json(b): Json<PortSet>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.ports")?;
    s.sw.set_port(&id, &b.name, b.on)
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, e))?;
    tracing::info!(
        "port {} of switch {id} {} by {}",
        b.name,
        if b.on { "enabled" } else { "shut down" },
        me.name
    );
    let def =
        s.sw.defs
            .read()
            .unwrap()
            .iter()
            .find(|d| d.id == id)
            .cloned();
    if let Some(def) = def {
        s.sw.poll(def).await;
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------- Topologie ----------

async fn topo(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let defs = s.sw.defs.read().unwrap().clone();
    let states = s.sw.states.read().unwrap();
    let leases = s.leases();
    let inv = s.inv.read().unwrap();
    let flags = inv.flags(now_ms(), ONLINE, &leases);
    let (nodes, links, _) = topology::build(&defs, &states, &inv, &flags);
    Ok(Json(json!({ "nodes": nodes, "links": links })))
}

// ---------- Multicast ----------

/// Les groupes vus sur tous les switchs.
fn seen_groups(s: &App) -> Vec<SeenGroup> {
    let defs = s.sw.defs.read().unwrap().clone();
    let states = s.sw.states.read().unwrap();
    let mut v = Vec::new();
    for d in &defs {
        if let Some(st) = states.get(&d.id).filter(|st| st.reachable) {
            for g in &st.groups {
                v.push(SeenGroup {
                    group: g.group,
                    source: g.source,
                    net: d.net,
                    switch: d.name.clone(),
                });
            }
        }
    }
    v
}

/// La convention tenue par Network (réglages) et les émetteurs du plan (l'aperçu).
async fn get_convention(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.convention")?;
    let inv = s.inv.read().unwrap();
    let core = s.core_emitter(&inv);
    let em = plan::emitters(&inv, core.as_ref());
    let emitters: Vec<Value> = em
        .iter()
        .map(|e| {
            let mut flows: Vec<&multicast::Flow> = e.flows.iter().collect();
            flows.sort_by_key(|f| f.n);
            json!({ "key": e.key, "name": e.name, "id": e.id,
                    "core": core.as_ref().is_some_and(|c| c.key == e.key),
                    "flows": flows.iter().map(|f| json!({ "n": f.n, "name": f.name, "video": f.video, "audio": f.audio[0] })).collect::<Vec<_>>() })
        })
        .collect();
    Ok(Json(json!({
        "convention": s.convention(),
        "held": s.held_convention().is_some(),
        "emitters": emitters,
    })))
}

#[derive(Deserialize)]
struct ConvIn {
    convention: multicast::Conv,
    #[serde(default)]
    dry: bool,
}

/// Change la convention (`dry` : seulement dire, par émetteur, combien d'adresses changent). L'ID
/// du Core ne peut pas être celui d'un équipement.
async fn set_convention(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<ConvIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.convention")?;
    let c = b.convention;
    if let Some(e) = c.issues().first() {
        return Err(err(StatusCode::BAD_REQUEST, *e));
    }
    let was = s.convention();
    let moved: Vec<Value> = {
        let inv = s.inv.read().unwrap();
        let core = s.core_emitter(&inv);
        let em = plan::emitters(&inv, core.as_ref());
        if let Some(e) = em.iter().find(|e| {
            core.as_ref().is_none_or(|x| x.key != e.key) && e.reserved().contains(&c.core)
        }) {
            return Err(err(
                StatusCode::CONFLICT,
                format!("ID {} already taken by {}", c.core, e.name),
            ));
        }
        em.iter()
            .filter(|e| core.as_ref().is_none_or(|x| x.key != e.key))
            .map(|e| json!({ "name": e.name, "moved": was.moved(&c, e) }))
            .filter(|v| v["moved"].as_u64() > Some(0))
            .collect()
    };
    if b.dry {
        return Ok(Json(json!({ "emitters": moved })));
    }
    let s2 = s.clone();
    blocking(move || s2.set_convention(c))
        .await?
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(
        json!({ "convention": s.convention(), "emitters": moved }),
    ))
}

async fn mcast(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let s2 = s.clone();
    let shared = blocking(move || s2.shared()).await?;
    let c = s.convention();
    let core_flows = shared.as_ref().map(core::flows).unwrap_or_default();
    let used = plan::usage(&core_flows);
    let seen = seen_groups(&s);
    let seen_set: BTreeSet<Ipv4Addr> = seen.iter().map(|g| g.group).collect();
    let cc = s.core_conv();
    let inv = s.inv.read().unwrap();
    let core = s.core_emitter(&inv);
    let em = plan::emitters(&inv, core.as_ref());
    // Les adresses des flux envoyés du Core (même saisies à la main) sont dans le plan.
    let core_addrs: BTreeSet<Ipv4Addr> = cc
        .as_ref()
        .map(|cc| cc.addresses().into_iter().map(|x| x.0).collect())
        .unwrap_or_default();
    let mut seen = seen;
    seen.retain(|g| !core_addrs.contains(&g.group));
    let prev = s.previous_convention();
    let gaps = plan::deviations(&c, prev.as_ref(), &inv, &em, &seen, &core_flows);
    let emitters: Vec<Value> = em
        .iter()
        .map(|e| {
            let r = e.reserved();
            let is_core = core.as_ref().is_some_and(|x| x.key == e.key);
            let (flows, extras) = match (&cc, is_core) {
                (Some(cc), true) => (plan::core_flows_view(cc, &used, &seen_set), Vec::new()),
                _ => plan::flows_view(&c, e, &used, &seen_set),
            };
            let mut v = inv.get(&e.key).map(pick_view).unwrap_or_else(|| json!({}));
            v["device"] = json!(e.key);
            v["name"] = json!(e.name);
            v["label"] = json!(inv.get(&e.key).map(|d| d.name.as_str()).unwrap_or(""));
            v["id"] = json!(e.id);
            v["reserved"] = json!([r.start(), r.end()]);
            v["flows"] = json!(flows);
            v["extras"] = json!(extras);
            v["count"] = json!(e.count());
            v["core"] = json!(is_core);
            v["gaps"] = json!(gaps
                .iter()
                .filter(|g| g.device.as_deref() == Some(e.key.as_str()))
                .count());
            v
        })
        .collect();
    let mut taken: BTreeSet<u32> = em.iter().flat_map(|e| e.reserved()).collect();
    taken.insert(c.core);
    let free = c.id_range().find(|i| !taken.contains(i)).unwrap_or(0);
    let candidates: Vec<Value> = candidates(&inv)
        .into_iter()
        .filter(|d| core.as_ref().is_none_or(|x| x.key != d.id))
        .map(pick_view)
        .collect();
    Ok(Json(json!({
        "emitters": emitters,
        "convention": c,
        "pattern": c.pattern(),
        "fromCore": cc.is_some(),
        "problems": multicast::validate(&c, &em),
        "deviations": gaps,
        "total": em.iter().map(|e| e.flows.len()).sum::<usize>(),
        "candidates": candidates,
        "freeId": free,
        "parts": multicast::PARTS,
        "core": shared.is_some(),
    })))
}

/// Des flux à ajouter : leur nombre, la norme de la vidéo et des deux audios (0 : sans), l'ANC,
/// leur nom.
#[derive(Deserialize, Clone)]
#[serde(default)]
struct NewFlows {
    count: u32,
    video: u8,
    audio: u8,
    anc: bool,
    /// Tel quel pour un flux, « Nom 1 », « Nom 2 »… pour plusieurs.
    name: String,
}

impl Default for NewFlows {
    fn default() -> NewFlows {
        NewFlows {
            count: 1,
            video: 20,
            audio: 30,
            anc: true,
            name: String::new(),
        }
    }
}

/// Le plus de flux ajoutés d'un coup.
const MAX_NEW: u32 = 500;

impl NewFlows {
    /// Les flux complets à ajouter à `e`, aux premiers numéros libres (ceux des flux supprimés
    /// d'abord).
    fn flows(&self, e: &multicast::Emitter) -> Result<Vec<multicast::Flow>, String> {
        let mut one = multicast::Flow::default();
        one.set_essences(self.video, self.audio, self.anc)?;
        let count = self.count.clamp(1, MAX_NEW);
        let name = self.name.trim();
        Ok(e.free_ns(count)
            .into_iter()
            .enumerate()
            .map(|(k, n)| {
                let name = match (name, count) {
                    ("", _) => String::new(),
                    (x, 1) => x.to_string(),
                    (x, _) => format!("{x} {}", k + 1),
                };
                multicast::Flow {
                    n,
                    name,
                    ..one.clone()
                }
            })
            .collect())
    }
}

/// Ce qui empêche un émetteur d'avoir ce plan : un ID hors de la plage (400), un ID pris par un
/// autre émetteur (409).
fn plan_fits(
    c: &multicast::Conv,
    inv: &Inventory,
    core: CoreEm,
    e: &multicast::Emitter,
) -> ApiResult<()> {
    let out = |id: u32| {
        err(
            StatusCode::BAD_REQUEST,
            format!("ID {id} out of {}-{}", c.ids[0], c.ids[1]),
        )
    };
    for x in e.essences() {
        if let Err(multicast::ConvError::Id(id)) = c.address(e.id, x.part, x.f) {
            return Err(out(id));
        }
    }
    if let Some(id) = e.reserved().find(|i| !c.id_range().contains(i)) {
        return Err(out(id));
    }
    if let Some(id) = id_taken(inv, core, &e.key, e.reserved()) {
        return Err(err(StatusCode::CONFLICT, format!("ID {id} already taken")));
    }
    // Une adresse (saisie à la main, ou de la convention) déjà à une autre essence : refusée,
    // sauf si elle l'était déjà.
    let plan = plan::emitters(inv, core);
    let before = plan
        .iter()
        .find(|x| x.key == e.key)
        .map(|old| clashes(c, &plan, old))
        .unwrap_or_default();
    if let Some((ip, who)) = clashes(c, &plan, e)
        .into_iter()
        .find(|(ip, _)| !before.contains_key(ip))
    {
        return Err(err(
            StatusCode::CONFLICT,
            format!("{ip} already used by {who}"),
        ));
    }
    Ok(())
}

/// Les adresses de `e` portées aussi par une autre de ses essences ou par un autre émetteur du
/// plan, avec cet autre.
fn clashes(
    c: &multicast::Conv,
    plan: &[multicast::Emitter],
    e: &multicast::Emitter,
) -> BTreeMap<Ipv4Addr, String> {
    let mut owner: HashMap<Ipv4Addr, String> = HashMap::new();
    for o in plan.iter().filter(|o| o.key != e.key) {
        for x in o.essences() {
            if let Ok(a) = c.at(o.id, &x) {
                for ip in [a.a, a.b] {
                    owner.entry(ip).or_insert_with(|| o.name.clone());
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for x in e.essences() {
        if let Ok(a) = c.at(e.id, &x) {
            for ip in [a.a, a.b] {
                match owner.get(&ip) {
                    Some(who) => {
                        out.insert(ip, who.clone());
                    }
                    None => {
                        owner.insert(ip, e.name.clone());
                    }
                }
            }
        }
    }
    out
}

/// Refusé pour l'émetteur du Core : ses flux se règlent dans le Core.
fn not_core(core: CoreEm, device: &str) -> ApiResult<()> {
    if core.is_some_and(|x| x.key == device) {
        return Err(err(
            StatusCode::CONFLICT,
            "the senders of the Core are set in the Core",
        ));
    }
    Ok(())
}

/// L'émetteur d'un équipement qui a un ID ST 2110 (pas celui du Core).
fn emitter_in(inv: &Inventory, core: CoreEm, device: &str) -> ApiResult<multicast::Emitter> {
    not_core(core, device)?;
    let d = inv
        .get(device)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
    if !(d.st2110 && d.id2110 > 0) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "this device has no ST 2110 ID",
        ));
    }
    Ok(plan::emitter_of(d))
}

/// Les flux qu'on ajouterait (les 50 premiers) et ce qui ne va pas : un ID hors de la plage, des
/// ID pris par d'autres, les ID réservés en plus.
fn preview_of(
    c: &multicast::Conv,
    inv: &Inventory,
    core: CoreEm,
    device: &str,
    b: &NewFlows,
) -> ApiResult<Value> {
    let e = emitter_in(inv, core, device)?;
    let new = b
        .flows(&e)
        .map_err(|m| err(StatusCode::BAD_REQUEST, m))?;
    let fresh = multicast::Emitter {
        flows: new.clone(),
        extras: Vec::new(),
        ..e.clone()
    };
    let mut error = None;
    let mut ids = BTreeSet::new();
    for x in fresh.essences() {
        match c.address(e.id, x.part, x.f) {
            Ok(a) => {
                ids.insert(a.id as u32);
            }
            Err(multicast::ConvError::Id(id)) => {
                error = Some(json!({ "id": id }));
                break;
            }
            Err(x) => return Err(err(StatusCode::BAD_REQUEST, x.to_string())),
        }
    }
    let plan = plan::emitters(inv, core);
    let clash: Vec<u32> = ids
        .iter()
        .copied()
        .filter(|i| {
            plan.iter()
                .any(|x| x.key != e.key && x.reserved().contains(i))
        })
        .collect();
    // Les ID que les nouveaux flux prennent en plus de ceux de l'émetteur.
    let had = e.reserved();
    let more: Vec<u32> = ids.iter().copied().filter(|i| !had.contains(i)).collect();
    let shown = multicast::Emitter {
        flows: new.iter().take(50).cloned().collect(),
        ..fresh
    };
    let (flows, _) = plan::flows_view(c, &shown, &HashMap::new(), &BTreeSet::new());
    Ok(json!({
        "count": new.len(),
        "flows": flows,
        "error": error,
        "clash": clash,
        "reserve": more.last().map(|b| [*had.start(), *b]),
    }))
}

/// L'aperçu : l'équipement et les flux à ajouter (une requête ne se lit pas aplatie).
#[derive(Deserialize)]
#[serde(default)]
struct PreviewQ {
    device: String,
    count: u32,
    video: u8,
    audio: u8,
    anc: bool,
}

impl Default for PreviewQ {
    fn default() -> PreviewQ {
        let d = NewFlows::default();
        PreviewQ {
            device: String::new(),
            count: d.count,
            video: d.video,
            audio: d.audio,
            anc: d.anc,
        }
    }
}

async fn preview(
    State(s): State<Arc<App>>,
    me: User,
    Query(q): Query<PreviewQ>,
) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let c = s.convention();
    let inv = s.inv.read().unwrap();
    let b = NewFlows {
        count: q.count,
        video: q.video,
        audio: q.audio,
        anc: q.anc,
        name: String::new(),
    };
    let core = s.core_emitter(&inv);
    preview_of(&c, &inv, core.as_ref(), &q.device, &b).map(Json)
}

/// Ajoute des flux à un émetteur, si leurs adresses sont libres.
fn add_to(
    c: &multicast::Conv,
    inv: &mut Inventory,
    core: CoreEm,
    device: &str,
    b: &NewFlows,
) -> ApiResult<u32> {
    let mut e = emitter_in(inv, core, device)?;
    let new = b
        .flows(&e)
        .map_err(|m| err(StatusCode::BAD_REQUEST, m))?;
    e.flows.extend(new.iter().cloned());
    plan_fits(c, inv, core, &e)?;
    let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
    d.mcast.extend(new.iter().cloned());
    d.mcast.sort_by_key(|f| f.n);
    Ok(new.len() as u32)
}

#[derive(Deserialize)]
struct FlowsIn {
    device: String,
    #[serde(flatten)]
    flows: NewFlows,
}

async fn add_flows(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<FlowsIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let c = s.convention();
    let n = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let core = s.core_emitter(&inv);
        add_to(&c, &mut inv, core.as_ref(), &b.device, &b.flows)?
    };
    s.save_inv();
    Ok(Json(json!({ "added": n })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FlowEdit {
    /// "" : sans nom ; absent : inchangé.
    name: Option<String>,
    /// Ses essences : la norme de la vidéo et des audios (0 : sans), l'ANC ; absentes : inchangées.
    ess: Option<(u8, u8, bool)>,
}

/// Change les essences d'un flux, si les adresses des essences ajoutées tiennent dans le plan.
fn set_ess(
    c: &multicast::Conv,
    inv: &mut Inventory,
    core: CoreEm,
    device: &str,
    n: u32,
    (video, audio, anc): (u8, u8, bool),
) -> ApiResult<()> {
    let mut e = emitter_in(inv, core, device)?;
    e.flows
        .iter_mut()
        .find(|f| f.n == n)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, format!("no flow {n}")))?
        .set_essences(video, audio, anc)
        .map_err(|m| err(StatusCode::BAD_REQUEST, m))?;
    plan_fits(c, inv, core, &e)?;
    let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
    d.mcast = e.flows;
    Ok(())
}

/// Renomme un flux.
fn edit_flow(d: &mut Device, n: u32, b: FlowEdit) -> ApiResult<()> {
    let f = d
        .mcast
        .iter_mut()
        .find(|f| f.n == n)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, format!("no flow {n}")))?;
    if let Some(name) = b.name {
        f.name = name.trim().to_string();
    }
    Ok(())
}

/// Une adresse A, B ou un port saisis à la main ("" ou 0 : selon la convention ; absent :
/// inchangé).
#[derive(Deserialize, Default)]
#[serde(default)]
struct AddrEdit {
    a: Option<String>,
    b: Option<String>,
    port: Option<u32>,
}

/// Une adresse de groupe multicast (224.0.0.0/4, hors du bloc local 224.0.0.0/24).
fn mcast_ip(v: &str) -> Result<Ipv4Addr, String> {
    let v = v.trim();
    let ip: Ipv4Addr = v
        .parse()
        .map_err(|_| format!("{v} is not an IPv4 address"))?;
    if !ip.is_multicast() || ip.octets()[..3] == [224, 0, 0] {
        return Err(format!("{ip} is not a multicast group"));
    }
    Ok(ip)
}

/// La place d'une essence dans son flux, dans une URL.
fn slot_of(v: &str) -> Option<multicast::Slot> {
    use multicast::Slot;
    Some(match v {
        "video" => Slot::Video,
        "audio1" => Slot::Audio1,
        "audio2" => Slot::Audio2,
        "anc" => Slot::Anc,
        _ => return None,
    })
}

/// La première essence du plan, autre que (`key`, `n`, `slot`), qui porte une de ces adresses.
fn owner_of(
    c: &multicast::Conv,
    plan: &[multicast::Emitter],
    skip: (&str, u32, multicast::Slot),
    ips: &[Ipv4Addr],
) -> Option<(Ipv4Addr, String)> {
    plan.iter().find_map(|o| {
        o.essences().into_iter().find_map(|x| {
            if (o.key.as_str(), x.flow, x.slot) == skip {
                return None;
            }
            let a = c.at(o.id, &x).ok()?;
            let ip = ips.iter().find(|ip| **ip == a.a || **ip == a.b)?;
            let who = match o.flows.iter().find(|f| f.n == x.flow) {
                Some(f) if !f.name.is_empty() => format!("{} · {}", o.name, f.name),
                Some(f) => format!("{} · {}", o.name, f.n),
                None => o.name.clone(),
            };
            Some((*ip, who))
        })
    })
}

/// Saisit à la main l'adresse A, B ou le port d'une essence ; la valeur de la convention (ou
/// vide) l'y remet. Refusé : une adresse qui n'est pas un groupe multicast, un port hors de 1 à
/// 65535, A = B, une adresse déjà à une autre essence du plan.
fn set_addr(
    c: &multicast::Conv,
    inv: &mut Inventory,
    core: CoreEm,
    device: &str,
    n: u32,
    slot: multicast::Slot,
    b: &AddrEdit,
) -> ApiResult<()> {
    use multicast::Slot;
    let bad = |m: String| err(StatusCode::BAD_REQUEST, m);
    let mut e = emitter_in(inv, core, device)?;
    let id = e.id;
    let fl = e
        .flows
        .iter_mut()
        .find(|f| f.n == n)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, format!("no flow {n}")))?;
    let part = match slot {
        Slot::Video => fl.video,
        Slot::Audio1 => fl.audio[0],
        Slot::Audio2 => fl.audio[1],
        Slot::Anc => fl.anc.then_some(40),
        Slot::Extra => None,
    }
    .ok_or_else(|| err(StatusCode::NOT_FOUND, format!("no such essence in flow {n}")))?;
    let conv = c
        .address(id, part, multicast::f_of(slot, n))
        .map_err(|x| bad(x.to_string()))?;
    let mut m = fl.manual.get(&slot).copied().unwrap_or_default();
    let ip = |v: &str, def: Ipv4Addr| -> ApiResult<Option<Ipv4Addr>> {
        if v.trim().is_empty() {
            return Ok(None);
        }
        let ip = mcast_ip(v).map_err(bad)?;
        Ok((ip != def).then_some(ip))
    };
    if let Some(v) = &b.a {
        m.a = ip(v, conv.a)?;
    }
    if let Some(v) = &b.b {
        m.b = ip(v, conv.b)?;
    }
    if let Some(p) = b.port {
        if p > 65535 {
            return Err(bad(format!("port {p} out of 1-65535")));
        }
        m.port = (p != 0 && p != conv.port as u32).then_some(p as u16);
    }
    let (a, bb) = (m.a.unwrap_or(conv.a), m.b.unwrap_or(conv.b));
    if a == bb {
        return Err(bad(format!("{a} on both A and B")));
    }
    if m.is_empty() {
        fl.manual.remove(&slot);
    } else {
        fl.manual.insert(slot, m);
    }
    let mut plan = plan::emitters(inv, core);
    if let Some(x) = plan.iter_mut().find(|x| x.key == device) {
        *x = e.clone();
    }
    if let Some((ip, who)) = owner_of(c, &plan, (device, n, slot), &[a, bb]) {
        return Err(err(
            StatusCode::CONFLICT,
            format!("{ip} already used by {who}"),
        ));
    }
    let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
    d.mcast = e.flows;
    Ok(())
}

async fn put_addr(
    State(s): State<Arc<App>>,
    me: User,
    Path((device, n, slot)): Path<(String, u32, String)>,
    Json(b): Json<AddrEdit>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let slot = slot_of(&slot).ok_or_else(|| err(StatusCode::NOT_FOUND, "no such essence"))?;
    let c = s.convention();
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let core = s.core_emitter(&inv);
        set_addr(&c, &mut inv, core.as_ref(), &device, n, slot, &b)?;
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

/// Remet selon la convention les adresses et ports saisis à la main d'un flux (`n`), ou de
/// tout l'émetteur ; refusé si une adresse de la convention est déjà prise. Le nombre d'essences
/// remises.
fn reset_conv(
    c: &multicast::Conv,
    inv: &mut Inventory,
    core: CoreEm,
    device: &str,
    n: Option<u32>,
) -> ApiResult<usize> {
    let mut e = emitter_in(inv, core, device)?;
    let mut k = 0;
    for f in e.flows.iter_mut().filter(|f| n.is_none_or(|n| f.n == n)) {
        k += f.manual.len();
        f.manual.clear();
    }
    plan_fits(c, inv, core, &e)?;
    let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
    d.mcast = e.flows;
    Ok(k)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ResetIn {
    /// Un flux ; absent : tous.
    n: Option<u32>,
}

async fn to_convention(
    State(s): State<Arc<App>>,
    me: User,
    Path(device): Path<String>,
    Json(b): Json<ResetIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let c = s.convention();
    let k = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let core = s.core_emitter(&inv);
        reset_conv(&c, &mut inv, core.as_ref(), &device, b.n)?
    };
    s.save_inv();
    tracing::info!("{k} essence(s) of {device} back to the convention by {}", me.name);
    Ok(Json(json!({ "reset": k })))
}

async fn put_flow(
    State(s): State<Arc<App>>,
    me: User,
    Path((device, n)): Path<(String, u32)>,
    Json(b): Json<FlowEdit>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let c = s.convention();
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let core = s.core_emitter(&inv);
        not_core(core.as_ref(), &device)?;
        if let Some(x) = b.ess {
            set_ess(&c, &mut inv, core.as_ref(), &device, n, x)?;
        }
        let d = inv
            .devices
            .iter_mut()
            .find(|x| x.id == device)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        edit_flow(d, n, b)?;
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

/// Supprime un flux : son numéro est libre, le prochain flux ajouté le reprend.
async fn delete_flow(
    State(s): State<Arc<App>>,
    me: User,
    Path((device, n)): Path<(String, u32)>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        not_core(s.core_emitter(&inv).as_ref(), &device)?;
        let d = inv
            .devices
            .iter_mut()
            .find(|x| x.id == device)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        let before = d.mcast.len();
        d.mcast.retain(|f| f.n != n);
        if d.mcast.len() == before {
            return Err(err(StatusCode::NOT_FOUND, format!("no flow {n}")));
        }
    }
    s.save_inv();
    tracing::info!("flow {n} of {device} deleted by {}", me.name);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct EmitterIn {
    device: String,
    id: u32,
}

async fn add_emitter(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<EmitterIn>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let c = s.convention();
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let core = s.core_emitter(&inv);
        not_core(core.as_ref(), &b.device)?;
        let d = inv
            .get(&b.device)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        if !c.id_range().contains(&b.id) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                format!("ID {} out of {}-{}", b.id, c.ids[0], c.ids[1]),
            ));
        }
        let mut e = plan::emitter_of(d);
        e.id = b.id;
        plan_fits(&c, &inv, core.as_ref(), &e)?;
        let d = inv.devices.iter_mut().find(|x| x.id == b.device).unwrap();
        d.st2110 = true;
        d.id2110 = b.id;
        d.known = true;
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

/// Les équipements qu'on peut faire émetteurs : marqués ST 2110, sans ID encore.
fn candidates(inv: &Inventory) -> Vec<&Device> {
    inv.devices
        .iter()
        .filter(|d| d.st2110 && d.id2110 == 0)
        .collect()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct EmitterEdit {
    /// Le nom saisi ("" : celui trouvé sur le réseau) ; absent : inchangé.
    name: Option<String>,
    id: u32,
    /// Seulement dire ce qui changerait.
    dry: bool,
}

/// Un émetteur sous un autre ID : combien d'essences changent d'adresse, les ID qu'il prendrait.
/// Refusé si l'un d'eux est à un autre émetteur ou hors de la plage.
fn emitter_edit(
    c: &multicast::Conv,
    inv: &Inventory,
    core: CoreEm,
    device: &str,
    id: u32,
) -> ApiResult<Value> {
    not_core(core, device)?;
    let d = inv
        .get(device)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
    let old = plan::emitter_of(d);
    let new = multicast::Emitter {
        id,
        ..old.clone()
    };
    if !c.id_range().contains(&id) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("ID {id} out of {}-{}", c.ids[0], c.ids[1]),
        ));
    }
    plan_fits(c, inv, core, &new)?;
    let moved = old
        .essences()
        .iter()
        .filter(|x| {
            c.at(old.id, x).ok().map(|a| (a.a, a.b))
                != c.at(new.id, x).ok().map(|a| (a.a, a.b))
        })
        .count();
    let r = new.reserved();
    Ok(json!({ "moved": moved, "reserved": [r.start(), r.end()] }))
}

/// Change un émetteur : son nom, son ID (ses adresses suivent).
async fn edit_emitter(
    State(s): State<Arc<App>>,
    me: User,
    Path(device): Path<String>,
    Json(b): Json<EmitterEdit>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let c = s.convention();
    let summary = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let core = s.core_emitter(&inv);
        let summary = emitter_edit(&c, &inv, core.as_ref(), &device, b.id)?;
        if b.dry {
            return Ok(Json(summary));
        }
        let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
        if let Some(n) = &b.name {
            d.name = n.trim().to_string();
        }
        d.st2110 = true;
        d.id2110 = b.id;
        d.known = true;
        summary
    };
    s.save_inv();
    tracing::info!("emitter {device} changed by {}: {summary}", me.name);
    Ok(Json(summary))
}

/// Retire un émetteur du plan : ses flux et son ID (les ID réservés sont libres). L'équipement
/// reste, toujours marqué ST 2110.
async fn drop_emitter(
    State(s): State<Arc<App>>,
    me: User,
    Path(device): Path<String>,
) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let n = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        not_core(s.core_emitter(&inv).as_ref(), &device)?;
        let d = inv
            .devices
            .iter_mut()
            .find(|x| x.id == device)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        let n = d.mcast.len() + d.extras.len();
        d.mcast.clear();
        d.extras.clear();
        d.id2110 = 0;
        n
    };
    s.save_inv();
    tracing::info!(
        "emitter {device} removed from the plan by {} ({n} flows)",
        me.name
    );
    Ok(Json(json!({ "flows": n })))
}

#[derive(Deserialize)]
struct FixIn {
    fixes: Vec<FixOne>,
}

#[derive(Deserialize)]
struct FixOne {
    device: String,
    part: u8,
    /// Le F proposé (son n° dans l'essence).
    n: u32,
}

/// Met dans le plan d'un équipement l'essence `part` de F `f` (un écart corrigé) : la vidéo et
/// l'ANC au flux F, l'audio au flux ⌈F/2⌉, 2110-41 et -43 hors flux. Le flux est créé s'il
/// manque.
fn fix_one(d: &mut Device, part: u8, f: u32) -> Result<(), String> {
    if f == 0 {
        return Err("flow numbers start at 1".into());
    }
    let n = match multicast::family(part) {
        Some(3) => f.div_ceil(2),
        Some(4) if part != 40 => {
            if d.mcast.iter().any(|x| x.n == f && x.anc) {
                return Err(format!("ANC {f} already in the plan"));
            }
            if !d.extras.iter().any(|x| x.n == f) {
                d.extras.push(multicast::Extra { part, n: f });
            }
            return Ok(());
        }
        Some(_) => f,
        None => return Err(format!("unknown ST 2110 part {part}")),
    };
    if part == 40 && d.extras.iter().any(|x| x.n == f) {
        return Err(format!("ANC {f} already taken"));
    }
    if !d.mcast.iter().any(|x| x.n == n) {
        d.mcast.push(multicast::Flow {
            n,
            ..multicast::Flow::default()
        });
        d.mcast.sort_by_key(|x| x.n);
    }
    let fl = d.mcast.iter_mut().find(|x| x.n == n).unwrap();
    match part {
        20 | 22 => {
            fl.video.get_or_insert(part);
        }
        30 | 31 => {
            fl.audio[((f - 1) % 2) as usize].get_or_insert(part);
        }
        _ => fl.anc = true,
    }
    Ok(())
}

/// Met dans le plan les essences proposées pour les écarts.
async fn fix(State(s): State<Arc<App>>, me: User, Json(b): Json<FixIn>) -> ApiResult<Json<Value>> {
    need(&s, &me, "network.multicast")?;
    let c = s.convention();
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let core = s.core_emitter(&inv);
        let mut next = inv.clone();
        for f in &b.fixes {
            not_core(core.as_ref(), &f.device)?;
            let d = next
                .devices
                .iter_mut()
                .find(|x| x.id == f.device)
                .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
            fix_one(d, f.part, f.n).map_err(|m| err(StatusCode::BAD_REQUEST, m))?;
        }
        let devices: BTreeSet<&str> = b.fixes.iter().map(|f| f.device.as_str()).collect();
        for d in devices {
            plan_fits(&c, &next, core.as_ref(), &emitter_in(&next, core.as_ref(), d)?)?;
        }
        *inv = next;
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

async fn csv(State(s): State<Arc<App>>, me: User) -> ApiResult<Response> {
    need(&s, &me, "network.export")?;
    let s2 = s.clone();
    let shared = blocking(move || s2.shared()).await?;
    let used = plan::usage(&shared.as_ref().map(core::flows).unwrap_or_default());
    let body = plan::csv(&s.convention(), &plan_of(&s), &used);
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"plan-multicast.csv\"".to_string(),
            ),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        inventory::tests::addr,
        multicast::{Conv, Extra, Flow},
    };

    fn inv() -> Inventory {
        let mut inv = Inventory {
            ranges: crate::inventory::tests::ranges(),
            ..Inventory::default()
        };
        // 130 flux : Audio 2 du flux 130 est F 260, l'ID 31 est pris.
        inv.devices.push(Device {
            id: "mix".into(),
            name: "Mélangeur".into(),
            st2110: true,
            id2110: 30,
            mcast: (1..=130).map(|n| Flow::full(n, "", 20, 30, false)).collect(),
            ..Device::default()
        });
        inv.devices.push(Device {
            id: "cam".into(),
            name: "CAM".into(),
            st2110: true,
            id2110: 32,
            ..Device::default()
        });
        inv.devices.push(Device {
            id: "x".into(),
            addrs: vec![addr("08:00:46:a1:01:19", "10.0.0.118", "")],
            ..Device::default()
        });
        inv
    }

    fn new(count: u32, name: &str) -> NewFlows {
        NewFlows {
            count,
            name: name.into(),
            ..NewFlows::default()
        }
    }

    #[test]
    fn previews() {
        let c = Conv::default();
        let inv = inv();
        let p = preview_of(&c, &inv, None, "mix", &new(2, "")).unwrap();
        assert_eq!(p["count"], 2);
        let f = &p["flows"][0];
        assert_eq!(f["n"], 131);
        assert_eq!(
            (&f["video"]["a"], &f["audio"][0]["a"], &f["audio"][1]["b"], &f["anc"]["a"]),
            (
                &json!("239.21.30.131"),
                &json!("239.31.31.7"),
                &json!("239.32.31.8"),
                &json!("239.41.30.131")
            )
        );
        assert!(p["error"].is_null());
        assert_eq!(p["clash"], json!([]));
        assert_eq!(p["reserve"], Value::Null);
        // Au-delà de F 508, l'ID 32 (celui de CAM) serait pris.
        let p = preview_of(&c, &inv, None, "mix", &new(200, "")).unwrap();
        assert_eq!((&p["clash"], &p["reserve"]), (&json!([32]), &json!([30, 32])));
        assert_eq!(p["flows"].as_array().unwrap().len(), 50);
        let mut inv2 = inv.clone();
        inv2.devices[0].id2110 = 254;
        let p = preview_of(&c, &inv2, None, "mix", &new(1, "")).unwrap();
        assert_eq!(p["error"], json!({ "id": 255 }));
        // Une norme qui n'est pas de la vidéo ; un équipement sans ID.
        let bad = NewFlows {
            video: 30,
            ..NewFlows::default()
        };
        assert!(preview_of(&c, &inv, None, "mix", &bad).is_err());
        assert!(preview_of(&c, &inv, None, "x", &new(1, "")).is_err());
    }

    #[test]
    fn flow_essences_chosen() {
        let c = Conv::default();
        let mut inv = inv();
        // Les essences choisies : sans vidéo, puis sans rien (refusé).
        let only = NewFlows {
            video: 0,
            anc: false,
            ..new(1, "Son")
        };
        add_to(&c, &mut inv, None, "cam", &only).unwrap();
        let f = inv.devices[1].mcast.last().unwrap().clone();
        assert_eq!((f.video, f.audio, f.anc), (None, [Some(30), Some(30)], false));
        let none = NewFlows {
            audio: 0,
            ..only.clone()
        };
        assert!(add_to(&c, &mut inv, None, "cam", &none).is_err());
        // Changées après coup : la vidéo ajoutée, l'audio retiré avec sa saisie à la main.
        let m = multicast::Manual {
            port: Some(5004),
            ..Default::default()
        };
        inv.devices[1].mcast.last_mut().unwrap().manual.insert(multicast::Slot::Audio1, m);
        set_ess(&c, &mut inv, None, "cam", f.n, (22, 0, true)).unwrap();
        let g = inv.devices[1].mcast.last().unwrap();
        assert_eq!((g.video, g.audio, g.anc, g.manual.len()), (Some(22), [None, None], true, 0));
        assert!(set_ess(&c, &mut inv, None, "cam", f.n, (0, 0, false)).is_err());
        assert!(set_ess(&c, &mut inv, None, "cam", f.n, (21, 30, true)).is_err());
    }

    #[test]
    fn flows_added_renamed_and_deleted() {
        let c = Conv::default();
        let mut inv = inv();
        assert_eq!(add_to(&c, &mut inv, None, "cam", &new(2, "Plateau")).unwrap(), 2);
        let names: Vec<&str> = inv.devices[1].mcast.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Plateau 1", "Plateau 2"]);
        assert!(inv.devices[1].mcast.iter().all(|f| f.anc));
        let d = &mut inv.devices[1];
        edit_flow(
            d,
            1,
            FlowEdit {
                name: Some(" Large ".into()),
                ..FlowEdit::default()
            },
        )
        .unwrap();
        assert_eq!((d.mcast[0].name.as_str(), d.mcast[0].anc), ("Large", true));
        assert!(edit_flow(d, 9, FlowEdit::default()).is_err());
        // Un flux supprimé : son numéro est repris par le suivant.
        d.mcast.retain(|f| f.n != 1);
        add_to(&c, &mut inv, None, "cam", &new(1, "Serré")).unwrap();
        let ns: Vec<(u32, &str)> = inv.devices[1]
            .mcast
            .iter()
            .map(|f| (f.n, f.name.as_str()))
            .collect();
        assert_eq!(ns, [(1, "Serré"), (2, "Plateau 2")]);
        // Une donnée 2110-41 en F 3 : le flux 3 est sauté.
        inv.devices[1].extras.push(Extra { part: 41, n: 3 });
        add_to(&c, &mut inv, None, "cam", &new(1, "")).unwrap();
        assert_eq!(inv.devices[1].mcast.last().unwrap().n, 4);
        // L'ID de CAM pris par le mélangeur s'il grandissait : refusé.
        assert_eq!(
            add_to(&c, &mut inv, None, "mix", &new(200, ""))
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
        assert!(add_to(&c, &mut inv, None, "x", &new(1, "")).is_err());
        // L'inventaire relu garde les flux.
        let back: Inventory = serde_json::from_str(&serde_json::to_string(&inv).unwrap()).unwrap();
        assert_eq!(back, inv);
    }

    #[test]
    fn addresses_by_hand() {
        use multicast::Slot;
        let c = Conv::default();
        let mut inv = inv();
        add_to(&c, &mut inv, None, "cam", &new(2, "")).unwrap();
        let ed = |a: &str, b: Option<&str>, port: Option<u32>| AddrEdit {
            a: Some(a.into()),
            b: b.map(Into::into),
            port,
        };
        // A et le port saisis : B reste selon la convention.
        set_addr(&c, &mut inv, None, "cam", 1, Slot::Video, &ed("239.100.0.1", None, Some(5004))).unwrap();
        let e = plan::emitter_of(&inv.devices[1]);
        let x = e.essences()[0];
        let a = c.at(e.id, &x).unwrap();
        assert_eq!((a.a, a.b, a.port), ("239.100.0.1".parse().unwrap(), "239.22.32.1".parse().unwrap(), 5004));
        let plan = plan::emitters(&inv, None);
        assert_eq!(multicast::find(&c, &plan, "239.100.0.1".parse().unwrap()).unwrap().1.slot, Slot::Video);
        // L'adresse de la convention qu'elle remplace n'est plus au plan.
        assert!(multicast::find(&c, &plan, "239.21.32.1".parse().unwrap()).is_none());
        let csv = plan::csv(&c, &plan, &HashMap::new());
        assert!(csv.contains(";Vidéo;ST 2110-20;239.100.0.1;239.22.32.1;5004;"), "{csv}");
        // Refusés : pas un groupe, le bloc local, A = B, un port trop grand, une adresse prise.
        let bad = |inv: &mut Inventory, b: AddrEdit| set_addr(&c, inv, None, "cam", 2, Slot::Video, &b).unwrap_err().0;
        assert_eq!(bad(&mut inv, ed("10.0.0.1", None, None)), StatusCode::BAD_REQUEST);
        assert_eq!(bad(&mut inv, ed("224.0.0.5", None, None)), StatusCode::BAD_REQUEST);
        assert_eq!(bad(&mut inv, ed("239.22.32.2", None, None)), StatusCode::BAD_REQUEST);
        assert_eq!(bad(&mut inv, ed("", None, Some(70000))), StatusCode::BAD_REQUEST);
        assert_eq!(bad(&mut inv, ed("239.100.0.1", None, None)), StatusCode::CONFLICT);
        assert_eq!(bad(&mut inv, ed("239.21.30.5", None, None)), StatusCode::CONFLICT);
        assert!(set_addr(&c, &mut inv, None, "cam", 9, Slot::Video, &ed("239.100.0.9", None, None)).is_err());
        // La valeur de la convention n'est plus « à la main ».
        set_addr(&c, &mut inv, None, "cam", 1, Slot::Video, &ed("239.21.32.1", None, None)).unwrap();
        assert_eq!(inv.devices[1].mcast[0].manual[&Slot::Video].port, Some(5004));
        set_addr(&c, &mut inv, None, "cam", 1, Slot::Video, &ed("", None, Some(0))).unwrap();
        assert!(inv.devices[1].mcast[0].manual.is_empty());
        // Selon la convention : un flux, ou tous.
        set_addr(&c, &mut inv, None, "cam", 1, Slot::Anc, &ed("239.100.0.2", Some("239.100.0.3"), None)).unwrap();
        set_addr(&c, &mut inv, None, "cam", 2, Slot::Audio2, &ed("239.100.0.4", None, None)).unwrap();
        assert_eq!(reset_conv(&c, &mut inv, None, "cam", Some(2)).unwrap(), 1);
        assert_eq!(inv.devices[1].mcast[0].manual.len(), 1);
        // L'adresse de la convention prise par une saisie d'un autre : refusé.
        set_addr(&c, &mut inv, None, "cam", 1, Slot::Video, &ed("239.100.0.5", None, None)).unwrap();
        set_addr(&c, &mut inv, None, "mix", 1, Slot::Video, &ed("239.21.32.1", None, None)).unwrap();
        assert_eq!(reset_conv(&c, &mut inv, None, "cam", None).unwrap_err().0, StatusCode::CONFLICT);
        set_addr(&c, &mut inv, None, "mix", 1, Slot::Video, &ed("", None, None)).unwrap();
        assert_eq!(reset_conv(&c, &mut inv, None, "cam", None).unwrap(), 2);
        // Un ajout de flux qui prendrait une adresse saisie ailleurs : refusé.
        set_addr(&c, &mut inv, None, "mix", 1, Slot::Video, &ed("239.21.32.3", None, None)).unwrap();
        assert_eq!(add_to(&c, &mut inv, None, "cam", &new(1, "")).unwrap_err().0, StatusCode::CONFLICT);
        // L'inventaire relu garde les saisies.
        let back: Inventory = serde_json::from_str(&serde_json::to_string(&inv).unwrap()).unwrap();
        assert_eq!(back, inv);
    }

    #[test]
    fn fixes() {
        let mut d = Device::default();
        // L'audio F 7 : Audio 1 du flux 4 ; puis sa vidéo et son ANC.
        fix_one(&mut d, 30, 7).unwrap();
        fix_one(&mut d, 20, 4).unwrap();
        fix_one(&mut d, 40, 4).unwrap();
        assert_eq!(
            d.mcast,
            [Flow {
                n: 4,
                video: Some(20),
                audio: [Some(30), None],
                anc: true,
                ..Flow::default()
            }]
        );
        // 2110-43 en F 4 : l'ANC du flux 4 y est déjà.
        assert!(fix_one(&mut d, 43, 4).is_err());
        fix_one(&mut d, 41, 5).unwrap();
        assert_eq!(d.extras, [Extra { part: 41, n: 5 }]);
        assert!(fix_one(&mut d, 40, 5).is_err());
        assert!(fix_one(&mut d, 21, 1).is_err());
        assert!(fix_one(&mut d, 20, 0).is_err());
        let e = plan::emitter_of(&d);
        let fs: Vec<(u8, u32)> = e.essences().iter().map(|x| (x.part, x.f)).collect();
        assert_eq!(fs, [(20, 4), (30, 7), (40, 4), (41, 5)]);
    }

    fn line(mac: &str, ip: &str, was: &str, want: &str, mode: Mode) -> AddrIn {
        AddrIn {
            mac: mac.into(),
            ip: ip.into(),
            was: was.into(),
            want: want.into(),
            mode,
            reserve: false,
        }
    }

    #[test]
    fn ranges_made_by_hand() {
        let mut inv = Inventory::default();
        inv.learn_ranges(&[Range::of("10.0.0.1".parse().unwrap(), 24, "eno1")]);
        let new = |range: &str, st2110: bool| RangeIn { range: range.into(), name: "Média".into(), st2110, ..RangeIn::default() };
        assert_eq!(set_range(&mut inv, new("192.168.50.10-40", true)).unwrap(), "192.168.50.10-192.168.50.40");
        assert_eq!(set_range(&mut inv, new("192.168.50.10-192.168.50.40", false)).unwrap_err().0, StatusCode::CONFLICT);
        assert_eq!(set_range(&mut inv, new("10.0.0.0/33", false)).unwrap_err().0, StatusCode::BAD_REQUEST);
        assert_eq!(set_range(&mut inv, new("10.0.0.0/8", false)).unwrap_err().0, StatusCode::BAD_REQUEST);
        // Une plage vue sur une carte : son nom et ST 2110, pas ses adresses.
        let edit = RangeIn { was: Some("10.0.0.0/24".into()), range: "10.9.9.0/24".into(), name: "Gestion".into(), st2110: false };
        assert_eq!(set_range(&mut inv, edit).unwrap(), "10.0.0.0/24");
        assert_eq!((inv.ranges[0].name.as_str(), inv.ranges[0].manual), ("Gestion", false));
        // Une plage à la main se déplace.
        let mv = RangeIn { was: Some("192.168.50.10-192.168.50.40".into()), range: "192.168.50.0/26".into(), name: "Média".into(), st2110: true };
        assert_eq!(set_range(&mut inv, mv).unwrap(), "192.168.50.0/26");
        assert!(inv.ranges.iter().any(|r| r.cidr() == "192.168.50.0/26" && r.manual && r.st2110));
    }

    #[test]
    fn editing_a_device() {
        let inv = inv();
        let mut d = inv.devices[2].clone();
        let b = DeviceIn {
            name: " CAM 5 ".into(),
            kind: "cam".into(),
            st2110: true,
            id2110: 31,
            ..DeviceIn::default()
        };
        // L'ID 31 est réservé au mélangeur.
        assert_eq!(apply(&mut d, b, &inv, None), Err("ID 31 already taken".into()));
        // La ligne vue reçoit son IP fixe ; deux IP de plus, dont une dans la même plage.
        let b = DeviceIn {
            name: "CAM 5".into(),
            kind: "cam".into(),
            st2110: false,
            id2110: 33,
            addrs: vec![
                line(
                    "08:00:46:a1:01:19",
                    "10.0.0.118",
                    "",
                    "10.0.0.35",
                    Mode::Auto,
                ),
                line("", "", "", "10.0.0.36", Mode::Fixed),
                line("", "", "", "192.168.10.35", Mode::Auto),
                line("", "", "", "", Mode::Dhcp),
            ],
            ..DeviceIn::default()
        };
        apply(&mut d, b, &inv, None).unwrap();
        assert_eq!((d.name.as_str(), d.id2110, d.known), ("CAM 5", 0, true));
        let wants: Vec<&str> = d.addrs.iter().map(|a| a.want.as_str()).collect();
        assert_eq!(wants, ["10.0.0.35", "10.0.0.36", "192.168.10.35"]);
        assert_eq!(d.addrs[0].mac, "08:00:46:a1:01:19");
        assert_eq!(d.addrs[1].mode, Mode::Fixed);
        // Une ligne vidée : la déclarée part ; la vue reste, sans IP fixe. Les lignes non
        // envoyées ne changent pas.
        let b = DeviceIn {
            name: "CAM 5".into(),
            addrs: vec![
                line(
                    "08:00:46:a1:01:19",
                    "10.0.0.118",
                    "10.0.0.35",
                    "",
                    Mode::Dhcp,
                ),
                line("", "", "10.0.0.36", "", Mode::Auto),
            ],
            ..DeviceIn::default()
        };
        apply(&mut d, b, &inv, None).unwrap();
        let wants: Vec<(&str, &str, Mode)> = d
            .addrs
            .iter()
            .map(|a| (a.ip.as_str(), a.want.as_str(), a.mode))
            .collect();
        assert_eq!(
            wants,
            [
                ("10.0.0.118", "", Mode::Dhcp),
                ("", "192.168.10.35", Mode::Auto)
            ]
        );
        let b = DeviceIn {
            addrs: vec![line("", "", "", "10.0.0", Mode::Auto)],
            ..DeviceIn::default()
        };
        assert!(apply(&mut d, b, &inv, None).is_err());
        // Un équipement jamais vu : sa MAC va à ses adresses.
        let mut n = Device::default();
        let b = DeviceIn {
            mac: "08-00-46-A1-01-55".into(),
            addrs: vec![
                line("", "", "", "10.0.0.55", Mode::Auto),
                line("", "", "", "192.168.10.55", Mode::Auto),
            ],
            ..DeviceIn::default()
        };
        apply(&mut n, b, &inv, None).unwrap();
        assert!(n.addrs.iter().all(|a| a.mac == "08:00:46:a1:01:55"));
    }

    #[test]
    fn emitters_to_pick_edit_and_drop() {
        let c = Conv::default();
        let mut inv = inv();
        // Seuls les équipements marqués ST 2110, sans ID, sont proposés.
        assert!(candidates(&inv).is_empty());
        inv.devices[2].st2110 = true;
        inv.devices.push(Device {
            id: "sw".into(),
            kind: "sw".into(),
            ..Device::default()
        });
        let c2: Vec<&str> = candidates(&inv).iter().map(|d| d.id.as_str()).collect();
        assert_eq!(c2, ["x"]);
        let v = pick_view(inv.get("x").unwrap());
        assert_eq!(
            (v["ip"].as_str(), v["vendor"].as_str()),
            (Some("10.0.0.118"), Some("Sony"))
        );
        // Changer l'ID du mélangeur : ses 390 essences changent d'adresse ; 31 et 32 (CAM) pris.
        let sum = emitter_edit(&c, &inv, None, "mix", 40).unwrap();
        assert_eq!(sum["moved"], 390);
        assert_eq!(sum["reserved"], json!([40, 41]));
        assert_eq!(emitter_edit(&c, &inv, None, "mix", 30).unwrap()["moved"], 0);
        assert_eq!(
            emitter_edit(&c, &inv, None, "mix", 31).unwrap_err().1,
            "ID 32 already taken"
        );
        assert_eq!(
            emitter_edit(&c, &inv, None, "mix", 254).unwrap_err().1,
            "ID 255 out of 1-254"
        );
        assert!(emitter_edit(&c, &inv, None, "mix", 0).is_err());
        assert!(emitter_edit(&c, &inv, None, "nope", 3).is_err());
    }

    #[test]
    fn the_core_emitter_is_read_only() {
        let c = Conv::default();
        let mut inv = inv();
        // Le Core (ID 5) : l'équipement « cam » est le serveur.
        let cc = crate::core::CoreConv::of(&crate::core::tests::sample()).unwrap();
        let core = plan::core_emitter("cam", "CAM", &cc);
        let core = Some(&core);
        assert_eq!(
            add_to(&c, &mut inv, core, "cam", &new(1, ""))
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
        assert!(preview_of(&c, &inv, core, "cam", &new(1, "")).is_err());
        assert_eq!(
            emitter_edit(&c, &inv, core, "cam", 40).unwrap_err().0,
            StatusCode::CONFLICT
        );
        assert!(not_core(core, "mix").is_ok());
        // L'ID du Core est pris.
        assert_eq!(
            emitter_edit(&c, &inv, core, "mix", 5).unwrap_err().1,
            "ID 5 already taken"
        );
        // La plage des ID vient de la convention du Core.
        let narrow = Conv {
            ids: [10, 100],
            ..Conv::default()
        };
        assert_eq!(
            emitter_edit(&narrow, &inv, None, "mix", 120).unwrap_err().1,
            "ID 120 out of 10-100"
        );
        assert_eq!(
            emitter_edit(&narrow, &inv, None, "mix", 100).unwrap_err().1,
            "ID 101 out of 10-100"
        );
    }

    /// Les droits de la fiche.
    fn declared() -> Vec<String> {
        include_str!("../strata-app.toml")
            .split("[[rights]]")
            .skip(1)
            .map(|b| {
                let id = b.lines().find_map(|l| l.strip_prefix("id = \"")).unwrap();
                id.trim_end_matches('"').to_string()
            })
            .collect()
    }

    /// Une requête d'une personne qui a ces droits (None : administrateur) : statut et texte.
    async fn ask(s: &Arc<App>, rights: Option<&[&str]>, method: &str, path: &str, body: Value) -> (u16, String) {
        use tower::ServiceExt;
        let mut r = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("x-strata-user-id", "u1")
            .header("x-strata-admin", if rights.is_none() { "1" } else { "0" });
        if let Some(l) = rights {
            r = r.header("x-strata-rights", l.join(","));
        }
        let res = routes()
            .with_state(s.clone())
            .oneshot(r.body(axum::body::Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let code = res.status().as_u16();
        let b = axum::body::to_bytes(res.into_body(), 1 << 22).await.unwrap();
        (code, String::from_utf8_lossy(&b).into_owned())
    }

    fn test_app(name: &str) -> (Arc<App>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("strata-network-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        (Arc::new(crate::tests::app(&dir)), dir)
    }

    /// Chaque droit écrit dans le code est dans la fiche.
    #[test]
    fn rights_of_the_code_are_declared() {
        let fiche = declared();
        for src in [include_str!("api.rs"), include_str!("main.rs")] {
            let code = src.split("#[cfg(test)]\nmod tests").next().unwrap();
            for x in code.split("\"network.").skip(1) {
                let id = format!("network.{}", x.split('"').next().unwrap());
                assert!(fiche.contains(&id), "{id} is not in strata-app.toml");
            }
        }
    }

    /// Chaque geste demande son droit et lui seul (en plus de l'accès) ; tous ceux de la fiche servent.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_gesture_has_its_right() {
        let (s, dir) = test_app("rights");
        let fiche = declared();
        let conv = serde_json::to_value(Conv::default()).unwrap();
        let sw = json!({ "name": "X", "host": "10.0.0.250" });
        let flows = json!({ "device": "x", "count": 1, "video": 20, "audio": 30, "anc": true });
        let em = "/api/multicast/emitters";
        let gestures: Vec<(&str, &str, String, Value)> = vec![
            ("network.manage", "POST", "/api/devices".into(), json!({ "name": "CAM 90" })),
            ("network.manage", "PUT", "/api/devices/x".into(), json!({ "name": "CAM 90" })),
            ("network.delete", "DELETE", "/api/devices/x".into(), Value::Null),
            ("network.delete", "POST", "/api/devices/remove".into(), json!({ "ids": ["x"], "flows": true })),
            ("network.scan", "POST", "/api/scan".into(), Value::Null),
            ("network.ranges", "POST", "/api/ranges".into(), json!({ "range": "10.9.9.0/24" })),
            ("network.ranges", "POST", "/api/ranges/remove".into(), json!({ "range": "10.9.9.0/24" })),
            ("network.export", "GET", "/api/dhcp/dnsmasq".into(), Value::Null),
            ("network.export", "GET", "/api/dhcp/isc".into(), Value::Null),
            ("network.export", "GET", "/api/multicast/plan.csv".into(), Value::Null),
            ("network.multicast", "POST", em.into(), json!({ "device": "x", "id": 90 })),
            ("network.multicast", "PUT", format!("{em}/x"), json!({ "name": "", "id": 90 })),
            ("network.multicast", "DELETE", format!("{em}/x"), Value::Null),
            ("network.multicast", "PUT", format!("{em}/x/flows/1"), json!({ "name": "a" })),
            ("network.multicast", "DELETE", format!("{em}/x/flows/1"), Value::Null),
            ("network.multicast", "PUT", format!("{em}/x/flows/1/video"), json!({ "port": 5004 })),
            ("network.multicast", "POST", format!("{em}/x/convention"), json!({})),
            ("network.multicast", "POST", "/api/multicast/flows".into(), flows),
            ("network.multicast", "POST", "/api/multicast/fix".into(), json!({ "fixes": [] })),
            ("network.convention", "GET", "/api/convention".into(), Value::Null),
            ("network.convention", "POST", "/api/convention".into(), json!({ "convention": conv, "dry": true })),
            ("network.switches.view", "GET", "/api/switches/x/config".into(), Value::Null),
            ("network.ports", "POST", "/api/switches/x/port".into(), json!({ "name": "Eth1/1", "on": false })),
            ("network.switches", "POST", "/api/switches/test".into(), sw.clone()),
            ("network.switches", "PUT", "/api/switches/x".into(), sw.clone()),
            ("network.switches", "DELETE", "/api/switches/x".into(), Value::Null),
            ("network.switches", "POST", "/api/switches".into(), sw),
        ];
        for (right, method, path, body) in &gestures {
            let at = format!("{right} {method} {path}");
            let others: Vec<&str> = fiche.iter().map(String::as_str).filter(|r| r != right).collect();
            let (code, text) = ask(&s, Some(&others), method, path, body.clone()).await;
            assert_eq!(code, 403, "{at} without the right: {text}");
            let (code, _) = ask(&s, Some(&[*right]), method, path, body.clone()).await;
            assert_eq!(code, 403, "{at} without the access");
            // 422 : le corps du test serait faux.
            let (code, text) = ask(&s, Some(&["network.access", *right]), method, path, body.clone()).await;
            assert!(![403, 405, 415, 422].contains(&code), "{at} with it: {code} {text}");
        }
        for r in &fiche {
            assert!(r == "network.access" || gestures.iter().any(|g| g.0 == r), "{r} is not used");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// L'ID 2110 d'un équipement est son émetteur dans le plan : le changer demande le droit du
    /// plan ; le renvoyer tel quel, non.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_id_of_a_device_needs_the_plan() {
        let (s, dir) = test_app("rights-id");
        let manage: &[&str] = &["network.access", "network.manage"];
        let both: &[&str] = &["network.access", "network.manage", "network.multicast"];
        let body = |name: &str, st: bool, id: u32| json!({ "name": name, "kind": "cam", "st2110": st, "id2110": id });
        // Nouveau : ST 2110 sans ID, oui ; avec un ID, non.
        assert_eq!(ask(&s, Some(manage), "POST", "/api/devices", body("CAM 91", true, 0)).await.0, 200);
        assert_eq!(ask(&s, Some(manage), "POST", "/api/devices", body("CAM 92", true, 201)).await.0, 403);
        let (code, text) = ask(&s, Some(both), "POST", "/api/devices", body("CAM 92", true, 201)).await;
        assert_eq!(code, 200, "{text}");
        let id = serde_json::from_str::<Value>(&text).unwrap()["id"].as_str().unwrap().to_string();
        let path = format!("/api/devices/{id}");
        // Le même ID : un autre nom suffit au droit de modifier.
        assert_eq!(ask(&s, Some(manage), "PUT", &path, body("CAM 93", true, 201)).await.0, 200);
        assert_eq!(ask(&s, Some(manage), "PUT", &path, body("CAM 94", true, 202)).await.0, 403);
        assert_eq!(ask(&s, Some(manage), "PUT", &path, body("CAM 94", false, 0)).await.0, 403);
        {
            let inv = s.inv.read().unwrap();
            let d = inv.devices.iter().find(|d| d.id == id).unwrap();
            assert_eq!((d.name.as_str(), d.id2110), ("CAM 93", 201));
        }
        assert_eq!(ask(&s, Some(both), "PUT", &path, body("CAM 94", true, 202)).await.0, 200);
        // Un administrateur a tous les droits.
        assert_eq!(ask(&s, None, "PUT", &path, body("CAM 95", false, 0)).await.0, 200);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
