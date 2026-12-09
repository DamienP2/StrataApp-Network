//! L'API de l'interface : les équipements et le scan (`network.manage` pour changer), les switchs
//! (`network.switches` pour les fiches, les identifiants et couper un port), la topologie et le
//! plan multicast (`network.manage` pour le changer). Tout demande `network.access`.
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
    inventory::{self, Addr, Assign, Device, Flags, Inventory, Mode},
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
        .route("/api/dhcp/{format}", get(dhcp))
        .route("/api/switches", get(switches).post(create_switch))
        .route("/api/switches/test", post(test_switch))
        .route(
            "/api/switches/{id}",
            get(switch).put(update_switch).delete(delete_switch),
        )
        .route("/api/switches/{id}/port", get(port).post(set_port))
        .route("/api/topology", get(topo))
        .route("/api/multicast", get(mcast))
        .route("/api/multicast/preview", get(preview))
        .route("/api/multicast/emitters", post(add_emitter))
        .route(
            "/api/multicast/emitters/{device}",
            put(edit_emitter).delete(drop_emitter),
        )
        .route("/api/multicast/emitters/{device}/names", put(name_flow))
        .route("/api/multicast/flows", post(add_flows))
        .route("/api/multicast/cut", post(cut_flows))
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

fn manage(s: &App, me: &User) -> ApiResult<()> {
    see(s, me)?;
    if me.can("network.manage") {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "you cannot change the devices"))
    }
}

fn switches_right(s: &App, me: &User) -> ApiResult<()> {
    see(s, me)?;
    if me.can("network.switches") {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "you cannot change the switches"))
    }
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
            json!({ "range": inv.key(i), "mac": i.mac, "ip": i.ip, "want": i.want, "seen": i.seen, "at": at_name(&i.at, names), "mode": i.mode,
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
        "assign": d.assign,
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
        "flows": d.flows.iter().map(|r| r.count).sum::<u32>(),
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
            (me.is_some() || used.contains(&cidr)).then(|| {
                let gaps = free.remove(&cidr).unwrap_or_default();
                json!({ "cidr": cidr, "iface": r.iface, "ip": me.map(|n| n.ip.to_string()), "here": me.is_some(),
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

async fn scan(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    manage(&s, &me)?;
    let s2 = s.clone();
    tokio::spawn(blocking(move || s2.scan_now()));
    Ok(Json(json!({ "ok": true })))
}

const KINDS: [&str; 12] = [
    "cam", "srv", "sw", "aud", "mix", "mon", "clk", "pc", "nas", "ap", "prt", "q",
];

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct DeviceIn {
    name: String,
    kind: String,
    mac: String,
    st2110: bool,
    id2110: u32,
    assign: Assign,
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
    /// Le badge : auto, fixed, dhcp.
    mode: Mode,
}

/// L'ID d'un autre émetteur que ces ID recouvrent.
fn id_taken(inv: &Inventory, me: &str, ids: std::ops::RangeInclusive<u32>) -> Option<u32> {
    let plan = plan::emitters(inv);
    ids.into_iter().find(|id| {
        plan.iter()
            .any(|e| e.key != me && e.reserved().contains(id))
    })
}

fn apply(d: &mut Device, b: DeviceIn, inv: &Inventory) -> Result<(), String> {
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
        let e = multicast::Emitter {
            key: d.id.clone(),
            name: String::new(),
            id: b.id2110,
            runs: d.flows.clone(),
            ..Default::default()
        };
        if let Some(id) = id_taken(inv, &d.id, e.reserved()) {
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
    d.assign = b.assign;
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
                d.addrs[k].want = want;
                d.addrs[k].mode = a.mode;
            }
            None if !want.is_empty() => {
                d.addrs.push(Addr {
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
    manage(&s, &me)?;
    let id = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let mut d = Device {
            id: inventory::new_id(),
            manual: true,
            first: now_ms(),
            ..Device::default()
        };
        apply(&mut d, b, &inv).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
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
    manage(&s, &me)?;
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let i = inv
            .devices
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        let mut d = inv.devices[i].clone();
        apply(&mut d, b, &inv).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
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
    manage(s, me)?;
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
    see(&s, &me)?;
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
    json!({ "clock": st.ptp.clock, "domain": st.ptp.domain, "grandmaster": st.ptp.grandmaster, "slave": slave, "locked": locked,
            "offset": st.ptp.offset_ns, "delay": st.ptp.delay_ns, "ports": st.ptp.ports.len() })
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
    plan::emitters(&s.inv.read().unwrap())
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
            let flow = multicast::find(&plan, g.group).map(|(e, f)| json!({ "name": e.name, "part": f.part, "n": f.n }));
            json!({ "group": g.group, "vlan": g.vlan, "source": g.source, "iif": g.iif, "ports": g.ports, "flow": flow,
                    "convention": multicast::parse(g.group).is_ok() })
        })
        .collect();
    let mut v = switch_view(&def, Some(st), s.sw.has_secret(&id));
    v["ports"] = json!(ports);
    v["mcast"] = json!(groups);
    v["log"] = json!(st.log);
    v["ptpPorts"] = json!(st.ptp.ports);
    Ok(Json(v))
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
    switches_right(&s, &me)?;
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
    switches_right(&s, &me)?;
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
    switches_right(&s, &me)?;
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
    switches_right(&s, &me)?;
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
    let states = s.sw.states.read().unwrap();
    let st = states
        .get(&id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such switch"))?;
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
    Ok(Json(json!({ "history": hist, "groups": groups })))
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
    switches_right(&s, &me)?;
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

async fn mcast(State(s): State<Arc<App>>, me: User) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let s2 = s.clone();
    let shared = blocking(move || s2.shared()).await?;
    let core_flows = shared.as_ref().map(core::flows).unwrap_or_default();
    let used = plan::usage(&core_flows);
    let seen = seen_groups(&s);
    let seen_set: BTreeSet<Ipv4Addr> = seen.iter().map(|g| g.group).collect();
    let inv = s.inv.read().unwrap();
    let em = plan::emitters(&inv);
    let gaps = plan::deviations(&inv, &em, &seen, &core_flows);
    let emitters: Vec<Value> = em
        .iter()
        .map(|e| {
            let r = e.reserved();
            let mut v = inv.get(&e.key).map(pick_view).unwrap_or_else(|| json!({}));
            v["device"] = json!(e.key);
            v["name"] = json!(e.name);
            v["label"] = json!(inv.get(&e.key).map(|d| d.name.as_str()).unwrap_or(""));
            v["id"] = json!(e.id);
            v["reserved"] = json!([r.start(), r.end()]);
            v["runs"] = json!(e.runs);
            v["names"] = json!(e.names);
            v["count"] = json!(e.count());
            v["gaps"] = json!(gaps
                .iter()
                .filter(|g| g.device.as_deref() == Some(e.key.as_str()))
                .count());
            v
        })
        .collect();
    let rows: BTreeMap<&str, Vec<plan::Row>> = em
        .iter()
        .map(|e| (e.key.as_str(), plan::rows(e, &used, &seen_set)))
        .collect();
    let taken: BTreeSet<u32> = em.iter().flat_map(|e| e.reserved()).collect();
    let free = (1..=254).find(|i| !taken.contains(i)).unwrap_or(0);
    let candidates: Vec<Value> = candidates(&inv).into_iter().map(pick_view).collect();
    Ok(Json(json!({
        "emitters": emitters,
        "rows": rows,
        "problems": multicast::validate(&em),
        "deviations": gaps,
        "total": em.iter().map(|e| e.count()).sum::<u32>(),
        "candidates": candidates,
        "freeId": free,
        "parts": multicast::PARTS,
        "core": shared.is_some(),
    })))
}

#[derive(Deserialize)]
struct PreviewQ {
    device: String,
    /// Les parties ST 2110, séparées par des virgules (une par essence).
    parts: String,
    count: u32,
}

/// `20,30,40` → les parties.
fn parts_of(s: &str) -> Result<Vec<u8>, String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| {
            x.parse::<u8>()
                .map_err(|_| format!("unknown ST 2110 part {x}"))
        })
        .collect()
}

/// Les adresses des flux qu'on ajouterait à ces parties (une par essence) : sous les mêmes
/// numéros, à partir du premier libre pour toutes ; et ce qui ne va pas.
fn preview_of(inv: &Inventory, device: &str, parts: &[u8], count: u32) -> Result<Value, String> {
    let d = inv.get(device).ok_or("no such device")?;
    if parts.is_empty() {
        return Err("no ST 2110 part".into());
    }
    let mut fams = BTreeSet::new();
    for &p in parts {
        let f = multicast::family(p).ok_or_else(|| format!("unknown ST 2110 part {p}"))?;
        if !fams.insert(f) {
            return Err("one standard per essence".into());
        }
    }
    let e = multicast::Emitter {
        key: d.id.clone(),
        name: d.title(),
        id: d.id2110,
        runs: d.flows.clone(),
        ..Default::default()
    };
    let from = e.first_free(parts);
    // Une essence en retard : ses numéros d'avant restent vides.
    let late = fams.iter().any(|f| e.last(*f) + 1 < from);
    let count = count.clamp(1, 5000);
    let mut rows = Vec::new();
    let mut error = None;
    let mut ids = BTreeSet::new();
    let mut issues = Vec::new();
    'rows: for n in from..from + count {
        let mut cells = Vec::new();
        for &part in parts {
            match multicast::address(d.id2110, part, n) {
                Ok(x) => {
                    ids.insert(x.id as u32);
                    for i in multicast::check(x.a, Some(x.b), x.port, part) {
                        if !issues.contains(&i) {
                            issues.push(i);
                        }
                    }
                    cells.push(json!({ "part": part, "a": x.a, "b": x.b, "port": x.port }));
                }
                Err(multicast::ConvError::Id(id)) => {
                    error = Some(json!({ "id": id }));
                    break 'rows;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        if rows.len() < 50 {
            rows.push(json!({ "n": n, "cells": cells }));
        }
    }
    let plan = plan::emitters(inv);
    let clash: Vec<u32> = ids
        .iter()
        .copied()
        .filter(|i| {
            *i != d.id2110
                && plan
                    .iter()
                    .any(|x| x.key != d.id && x.reserved().contains(i))
        })
        .collect();
    // Les nouveaux flux prennent plusieurs ID : ils sont réservés à l'équipement.
    let lo = ids.iter().next().copied().unwrap_or(d.id2110);
    let hi = ids.iter().last().copied().unwrap_or(d.id2110);
    Ok(
        json!({ "from": from, "count": count, "late": late, "rows": rows, "error": error, "clash": clash, "issues": issues, "reserve": if hi > lo { Some([lo, hi]) } else { None } }),
    )
}

async fn preview(
    State(s): State<Arc<App>>,
    me: User,
    Query(q): Query<PreviewQ>,
) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let parts = parts_of(&q.parts).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let inv = s.inv.read().unwrap();
    preview_of(&inv, &q.device, &parts, q.count)
        .map(Json)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))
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
    manage(&s, &me)?;
    if !(1..=254).contains(&b.id) {
        return Err(err(StatusCode::BAD_REQUEST, "the ID goes from 1 to 254"));
    }
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let d = inv
            .get(&b.device)
            .cloned()
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        let e = multicast::Emitter {
            key: d.id.clone(),
            name: String::new(),
            id: b.id,
            runs: d.flows.clone(),
            ..Default::default()
        };
        if let Some(id) = id_taken(&inv, &d.id, e.reserved()) {
            return Err(err(StatusCode::CONFLICT, format!("ID {id} already taken")));
        }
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
    /// Le nombre de flux de chaque partie ST 2110 ; une partie absente ne change pas.
    counts: BTreeMap<u8, u32>,
    /// Seulement dire ce qui changerait.
    dry: bool,
}

/// Un émetteur changé (ID, flux par partie) : ses nouvelles suites, et combien de flux changent
/// d'adresse, partent ou arrivent. Refusé si un ID qu'il prendrait est à un autre ou hors 1-254.
fn emitter_edit(
    inv: &Inventory,
    device: &str,
    id: u32,
    counts: &BTreeMap<u8, u32>,
) -> Result<(Vec<multicast::Run>, Value), (StatusCode, String)> {
    let bad = |m: String| err(StatusCode::BAD_REQUEST, m);
    let d = inv
        .get(device)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
    if !(1..=254).contains(&id) {
        return Err(bad("the ID goes from 1 to 254".into()));
    }
    if let Some(p) = counts.keys().find(|p| multicast::family(**p).is_none()) {
        return Err(bad(format!("unknown ST 2110 part {p}")));
    }
    let runs = multicast::set_counts(&d.flows, counts);
    let new = multicast::Emitter {
        key: d.id.clone(),
        name: String::new(),
        id,
        runs: runs.clone(),
        ..Default::default()
    };
    for f in new.flows() {
        if let Err(multicast::ConvError::Id(x)) = multicast::address(id, f.part, f.n) {
            return Err(bad(format!("ID {x} out of 1-254")));
        }
    }
    if let Some(x) = id_taken(inv, &d.id, new.reserved()) {
        return Err(err(StatusCode::CONFLICT, format!("ID {x} already taken")));
    }
    // Chaque flux : sa partie et son rang dans sa partie → son adresse A.
    let addrs = |e: &multicast::Emitter| -> BTreeMap<(u8, u32), Option<Ipv4Addr>> {
        let mut rank: BTreeMap<u8, u32> = BTreeMap::new();
        e.flows()
            .into_iter()
            .map(|f| {
                let k = rank.entry(f.part).or_insert(0);
                *k += 1;
                (
                    (f.part, *k),
                    multicast::address(e.id, f.part, f.n).ok().map(|x| x.a),
                )
            })
            .collect()
    };
    let old = multicast::Emitter {
        key: d.id.clone(),
        name: String::new(),
        id: d.id2110,
        runs: d.flows.clone(),
        ..Default::default()
    };
    let (before, after) = (addrs(&old), addrs(&new));
    let moved = after
        .iter()
        .filter(|(k, a)| before.get(*k).is_some_and(|b| b != *a))
        .count();
    let removed = before.keys().filter(|k| !after.contains_key(*k)).count();
    let added = after.keys().filter(|k| !before.contains_key(*k)).count();
    let r = new.reserved();
    Ok((
        runs,
        json!({ "moved": moved, "removed": removed, "added": added, "reserved": [r.start(), r.end()] }),
    ))
}

/// Change un émetteur : son nom, son ID (ses adresses suivent), ses flux par partie.
async fn edit_emitter(
    State(s): State<Arc<App>>,
    me: User,
    Path(device): Path<String>,
    Json(b): Json<EmitterEdit>,
) -> ApiResult<Json<Value>> {
    manage(&s, &me)?;
    let summary = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let (runs, summary) = emitter_edit(&inv, &device, b.id, &b.counts)?;
        if b.dry {
            return Ok(Json(summary));
        }
        let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
        if let Some(n) = &b.name {
            d.name = n.trim().to_string();
        }
        d.st2110 = true;
        d.id2110 = b.id;
        d.flows = runs;
        multicast::prune_names(&mut d.flow_names, &d.flows);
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
    manage(&s, &me)?;
    let n = {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let d = inv
            .devices
            .iter_mut()
            .find(|x| x.id == device)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        let n: u32 = d.flows.iter().map(|r| r.count).sum();
        d.flows.clear();
        d.flow_names.clear();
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

#[derive(Deserialize, Default)]
#[serde(default)]
struct FlowsIn {
    device: String,
    /// Les parties (une par essence) : ajoutées liées, sous les mêmes numéros.
    parts: Vec<u8>,
    count: u32,
    /// Le nom des lignes : tel quel pour un flux, « Nom 1 », « Nom 2 »… pour plusieurs.
    name: String,
}

/// Les noms de `count` lignes à partir de `from`.
fn names_for(name: &str, from: u32, count: u32) -> Vec<(u32, String)> {
    let name = name.trim();
    if name.is_empty() {
        return Vec::new();
    }
    (0..count)
        .map(|k| {
            let n = if count == 1 {
                name.to_string()
            } else {
                format!("{name} {}", k + 1)
            };
            (from + k, n)
        })
        .collect()
}

/// Ajoute des flux à un émetteur (liés : les mêmes numéros dans chaque essence, un trou pour
/// une essence en retard), si leurs adresses sont libres ; nomme leurs lignes.
fn add_checked(s: &App, device: &str, parts: &[u8], count: u32, name: &str) -> ApiResult<()> {
    let _w = s.write.lock().unwrap();
    let mut inv = s.inv.write().unwrap();
    add_to(&mut inv, device, parts, count, name)
}

fn add_to(
    inv: &mut Inventory,
    device: &str,
    parts: &[u8],
    count: u32,
    name: &str,
) -> ApiResult<()> {
    let d = inv
        .get(device)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
    if !(d.st2110 && d.id2110 > 0) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "this device has no ST 2110 ID",
        ));
    }
    let p = preview_of(inv, device, parts, count).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    if let Some(id) = p["error"]["id"].as_u64() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("ID {id} out of 1-254"),
        ));
    }
    if let Some(id) = p["clash"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_u64)
    {
        return Err(err(StatusCode::CONFLICT, format!("ID {id} already taken")));
    }
    let from = p["from"].as_u64().unwrap_or(1) as u32;
    let count = p["count"].as_u64().unwrap_or(1) as u32;
    let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
    for &part in parts {
        multicast::add_at(&mut d.flows, part, from, count);
    }
    d.flow_names.extend(names_for(name, from, count));
    Ok(())
}

async fn add_flows(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<FlowsIn>,
) -> ApiResult<Json<Value>> {
    manage(&s, &me)?;
    add_checked(&s, &b.device, &b.parts, b.count.clamp(1, 5000), &b.name)?;
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct NameIn {
    /// Le n° de flux F (la ligne).
    n: u32,
    /// "" : sans nom.
    name: String,
}

/// Nomme une ligne du plan d'un émetteur (vide : sans nom).
fn rename(d: &mut Device, n: u32, name: &str) -> Result<(), String> {
    let e = multicast::Emitter {
        runs: d.flows.clone(),
        ..Default::default()
    };
    if !e.flows().iter().any(|f| f.n == n) {
        return Err(format!("no flow {n}"));
    }
    match name.trim() {
        "" => d.flow_names.remove(&n),
        x => d.flow_names.insert(n, x.to_string()),
    };
    Ok(())
}

async fn name_flow(
    State(s): State<Arc<App>>,
    me: User,
    Path(device): Path<String>,
    Json(b): Json<NameIn>,
) -> ApiResult<Json<Value>> {
    manage(&s, &me)?;
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let d = inv
            .devices
            .iter_mut()
            .find(|x| x.id == device)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        rename(d, b.n, &b.name).map_err(|e| err(StatusCode::NOT_FOUND, e))?;
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct CutIn {
    device: String,
    part: u8,
    from: u32,
}

/// Retire les flux d'une essence à partir d'un n°.
async fn cut_flows(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<CutIn>,
) -> ApiResult<Json<Value>> {
    manage(&s, &me)?;
    {
        let _w = s.write.lock().unwrap();
        let mut inv = s.inv.write().unwrap();
        let d = inv
            .devices
            .iter_mut()
            .find(|x| x.id == b.device)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
        let fam = multicast::family(b.part)
            .ok_or_else(|| err(StatusCode::BAD_REQUEST, "unknown ST 2110 part"))?;
        multicast::cut(&mut d.flows, fam, b.from.max(1));
        multicast::prune_names(&mut d.flow_names, &d.flows);
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct FixIn {
    fixes: Vec<FixOne>,
}

#[derive(Deserialize)]
struct FixOne {
    device: String,
    part: u8,
    /// Le n° proposé : le plan va jusqu'à lui.
    n: u32,
}

/// Met dans le plan les flux proposés pour les écarts.
async fn fix(State(s): State<Arc<App>>, me: User, Json(b): Json<FixIn>) -> ApiResult<Json<Value>> {
    manage(&s, &me)?;
    let mut need: BTreeMap<(String, u8), u32> = BTreeMap::new();
    for f in b.fixes {
        let e = need.entry((f.device, f.part)).or_insert(0);
        *e = (*e).max(f.n);
    }
    for ((device, part), n) in need {
        let next = {
            let inv = s.inv.read().unwrap();
            let d = inv
                .get(&device)
                .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
            multicast::Emitter {
                key: d.id.clone(),
                name: String::new(),
                id: d.id2110,
                runs: d.flows.clone(),
                ..Default::default()
            }
            .next(part)
        };
        if n >= next {
            add_checked(&s, &device, &[part], n - next + 1, "")?;
        }
    }
    s.save_inv();
    Ok(Json(json!({ "ok": true })))
}

async fn csv(State(s): State<Arc<App>>, me: User) -> ApiResult<Response> {
    see(&s, &me)?;
    let s2 = s.clone();
    let shared = blocking(move || s2.shared()).await?;
    let used = plan::usage(&shared.as_ref().map(core::flows).unwrap_or_default());
    let body = plan::csv(&plan_of(&s), &used);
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
    use crate::{inventory::tests::addr, multicast::Run};

    fn inv() -> Inventory {
        let mut inv = Inventory {
            ranges: crate::inventory::tests::ranges(),
            ..Inventory::default()
        };
        inv.devices.push(Device {
            id: "mix".into(),
            name: "Mélangeur".into(),
            st2110: true,
            id2110: 30,
            flows: vec![Run::new(30, 300)],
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

    #[test]
    fn previews() {
        let inv = inv();
        let p = preview_of(&inv, "mix", &[30], 2).unwrap();
        assert_eq!(p["from"], 301);
        assert_eq!(p["late"], false);
        assert_eq!(p["rows"][0]["cells"][0]["a"], "239.31.31.47");
        assert!(p["clash"].as_array().unwrap().is_empty());
        // Au-delà de 508 flux, l'ID 32 (celui de CAM) serait pris.
        let p = preview_of(&inv, "mix", &[30], 300).unwrap();
        assert_eq!(p["clash"], json!([32]));
        assert_eq!(p["reserve"], json!([31, 32]));
        let mut inv2 = inv.clone();
        inv2.devices[0].id2110 = 254;
        let p = preview_of(&inv2, "mix", &[30], 1).unwrap();
        assert_eq!(p["error"], json!({ "id": 255 }));
        // Liés : vidéo et audio sous les mêmes numéros, après les 300 flux audio.
        let p = preview_of(&inv, "mix", &[20, 30], 1).unwrap();
        assert_eq!(
            (p["from"].as_u64(), p["late"].as_bool()),
            (Some(301), Some(true))
        );
        assert_eq!(
            (
                &p["rows"][0]["cells"][0]["a"],
                &p["rows"][0]["cells"][1]["a"]
            ),
            (&json!("239.21.31.47"), &json!("239.31.31.47"))
        );
        assert!(preview_of(&inv, "mix", &[20, 22], 1).is_err());
        assert!(preview_of(&inv, "mix", &[], 1).is_err());
        assert!(preview_of(&inv, "mix", &[21], 1).is_err());
        assert_eq!(parts_of("20, 30,40").unwrap(), [20, 30, 40]);
        assert!(parts_of("20,x").is_err());
    }

    #[test]
    fn linked_flows_and_names() {
        let mut inv = inv();
        inv.devices[1].flows = vec![Run::new(20, 1), Run::new(30, 2), Run::new(40, 1)];
        // Liés : vidéo, audio et données à partir du flux 3 ; la vidéo et les données sautent le 2.
        add_to(&mut inv, "cam", &[20, 30, 40], 2, "Caméra").unwrap();
        let d = inv.get("cam").unwrap().clone();
        assert_eq!(
            d.flows,
            vec![
                Run::new(20, 1),
                Run::new(30, 4),
                Run::new(40, 1),
                Run {
                    part: 20,
                    count: 2,
                    gap: 1
                },
                Run {
                    part: 40,
                    count: 2,
                    gap: 1
                },
            ]
        );
        assert_eq!(
            d.flow_names.values().cloned().collect::<Vec<_>>(),
            ["Caméra 1", "Caméra 2"]
        );
        assert_eq!(d.flow_names.keys().copied().collect::<Vec<_>>(), [3, 4]);
        // Séparés : une essence, à la suite de ses flux ; un seul flux : le nom tel quel.
        add_to(&mut inv, "cam", &[31], 1, "Retour").unwrap();
        let d = inv.get("cam").unwrap().clone();
        assert_eq!(d.flow_names[&5], "Retour");
        let plan = plan::emitters(&inv);
        let e = plan.iter().find(|e| e.key == "cam").unwrap();
        let fl: Vec<(u8, u32)> = e.flows().iter().map(|f| (f.part, f.n)).collect();
        assert_eq!(
            fl,
            [
                (20, 1),
                (30, 1),
                (30, 2),
                (30, 3),
                (30, 4),
                (40, 1),
                (20, 3),
                (20, 4),
                (40, 3),
                (40, 4),
                (31, 5)
            ]
        );
        assert!(multicast::validate(&plan).is_empty());
        // Renommer une ligne ; vide : sans nom ; une ligne sans flux : refusé.
        let d = inv.devices.iter_mut().find(|x| x.id == "cam").unwrap();
        rename(d, 2, "  PGM ").unwrap();
        assert_eq!(d.flow_names[&2], "PGM");
        rename(d, 2, "").unwrap();
        assert!(!d.flow_names.contains_key(&2));
        assert!(rename(d, 9, "x").is_err());
        // L'export CSV porte les noms.
        let c = plan::csv(&plan::emitters(&inv), &HashMap::new());
        assert!(c.contains("CAM;32;ST 2110-20;3;Caméra 1;239.21.32.3;239.22.32.3;20000;\n"));
        assert!(c.contains("CAM;32;ST 2110-30;1;;239.31.32.1;"));
        // Modifier l'émetteur avec des trous : les numéros restent, rien ne bouge ; la vidéo
        // réduite à un flux perd ses lignes 3 et 4, leurs noms restent (l'audio y est).
        let counts: BTreeMap<u8, u32> = [(20, 1)].into_iter().collect();
        let (runs, sum) = emitter_edit(&inv, "cam", 32, &counts).unwrap();
        assert_eq!(
            (sum["moved"].as_u64(), sum["removed"].as_u64()),
            (Some(0), Some(2))
        );
        let e = multicast::Emitter {
            id: 32,
            runs,
            ..Default::default()
        };
        assert!(e.flows().iter().any(|f| (f.part, f.n) == (40, 4)));
        // Un autre ID : tout suit, les trous aussi.
        let (_, sum) = emitter_edit(&inv, "cam", 50, &BTreeMap::new()).unwrap();
        assert_eq!(sum["moved"], 11);
        // Les noms des lignes qui n'ont plus de flux partent.
        let d = inv.devices.iter_mut().find(|x| x.id == "cam").unwrap();
        multicast::cut(&mut d.flows, 2, 1);
        multicast::cut(&mut d.flows, 3, 4);
        multicast::cut(&mut d.flows, 4, 1);
        multicast::prune_names(&mut d.flow_names, &d.flows);
        assert_eq!(d.flow_names.keys().copied().collect::<Vec<_>>(), [3]);
        // L'inventaire relu garde les trous et les noms ; un fichier d'avant (sans eux) se lit.
        let back: Inventory = serde_json::from_str(&serde_json::to_string(&inv).unwrap()).unwrap();
        assert_eq!(back, inv);
        let old: Device =
            serde_json::from_str(r#"{"id":"o","flows":[{"part":30,"count":2}]}"#).unwrap();
        assert_eq!(
            (old.flows, old.flow_names.len()),
            (vec![Run::new(30, 2)], 0)
        );
    }

    fn line(mac: &str, ip: &str, was: &str, want: &str, mode: Mode) -> AddrIn {
        AddrIn {
            mac: mac.into(),
            ip: ip.into(),
            was: was.into(),
            want: want.into(),
            mode,
        }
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
        assert_eq!(apply(&mut d, b, &inv), Err("ID 31 already taken".into()));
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
        apply(&mut d, b, &inv).unwrap();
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
        apply(&mut d, b, &inv).unwrap();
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
        assert!(apply(&mut d, b, &inv).is_err());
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
        apply(&mut n, b, &inv).unwrap();
        assert!(n.addrs.iter().all(|a| a.mac == "08:00:46:a1:01:55"));
    }

    #[test]
    fn emitters_to_pick_edit_and_drop() {
        let mut inv = inv();
        // Seuls les équipements marqués ST 2110, sans ID, sont proposés.
        assert!(candidates(&inv).is_empty());
        inv.devices[2].st2110 = true;
        inv.devices.push(Device {
            id: "sw".into(),
            kind: "sw".into(),
            ..Device::default()
        });
        let c: Vec<&str> = candidates(&inv).iter().map(|d| d.id.as_str()).collect();
        assert_eq!(c, ["x"]);
        let v = pick_view(inv.get("x").unwrap());
        assert_eq!(
            (v["ip"].as_str(), v["vendor"].as_str()),
            (Some("10.0.0.118"), Some("Sony"))
        );
        // Changer l'ID du mélangeur : ses 300 flux changent d'adresse ; 31 et 32 (CAM) pris.
        let counts = BTreeMap::new();
        let (_, sum) = emitter_edit(&inv, "mix", 40, &counts).unwrap();
        assert_eq!(sum["moved"], 300);
        assert_eq!(sum["reserved"], json!([40, 41]));
        assert_eq!(
            emitter_edit(&inv, "mix", 31, &counts).unwrap_err().1,
            "ID 32 already taken"
        );
        assert_eq!(
            emitter_edit(&inv, "mix", 254, &counts).unwrap_err().1,
            "ID 255 out of 1-254"
        );
        assert!(emitter_edit(&inv, "mix", 0, &counts).is_err());
        // Ses flux par partie : 30 → 10, 31 → 4 ; rien ne change d'adresse, 290 partent, 4 arrivent.
        let counts: BTreeMap<u8, u32> = [(30, 10), (31, 4)].into_iter().collect();
        let (runs, sum) = emitter_edit(&inv, "mix", 30, &counts).unwrap();
        assert_eq!(runs, vec![Run::new(30, 10), Run::new(31, 4)]);
        assert_eq!(
            (
                sum["moved"].as_u64(),
                sum["removed"].as_u64(),
                sum["added"].as_u64()
            ),
            (Some(0), Some(290), Some(4))
        );
        assert!(emitter_edit(&inv, "mix", 30, &[(25, 1)].into_iter().collect()).is_err());
    }
}
