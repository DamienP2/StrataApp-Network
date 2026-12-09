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
    inventory::{self, Assign, Device, Flags, Inventory, Mode, Net},
    multicast, names,
    plan::{self, SeenGroup},
    switches::{now_ms, Role, Secret, SwState, SwitchDef},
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

fn device_view(d: &Device, f: &Flags, names: &HashMap<String, String>) -> Value {
    let ifs: BTreeMap<Net, Value> = d
        .ifs
        .iter()
        .map(|(n, i)| (*n, json!({ "mac": i.mac, "ip": i.ip, "want": i.want, "seen": i.seen, "at": at_name(&i.at, names), "mode": i.mode })))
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
        "cells": f.cells,
        "dhcpBy": f.by,
        "ifs": ifs,
        "flows": d.flows.iter().map(|r| r.count).sum::<u32>(),
    })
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
        .map(|d| device_view(d, &flags[&d.id], &names))
        .collect();
    let nets: Vec<Value> = s
        .nets
        .read()
        .unwrap()
        .iter()
        .map(|n| json!({ "net": n.net, "iface": n.iface, "ip": n.ip, "cidr": n.cidr(), "prefix": n.prefix }))
        .collect();
    Ok(Json(json!({
        "nets": nets,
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
    want: BTreeMap<Net, String>,
    /// Le badge de chaque adresse : auto, fixed, dhcp.
    modes: BTreeMap<Net, Mode>,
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
    for ip in b.want.values() {
        if !ip.trim().is_empty() && ip.trim().parse::<Ipv4Addr>().is_err() {
            return Err(format!("bad address {}", ip.trim()));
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
        };
        if let Some(id) = id_taken(inv, &d.id, e.reserved()) {
            return Err(format!("ID {id} already taken"));
        }
    }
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
    for n in Net::ALL {
        let want = b
            .want
            .get(&n)
            .map(|x| x.trim().to_string())
            .unwrap_or_default();
        // Pas ST 2110 : seulement la gestion.
        let want = if n != Net::G && !b.st2110 {
            String::new()
        } else {
            want
        };
        if want.is_empty() && !d.ifs.contains_key(&n) {
            continue;
        }
        let i = d.ifs.entry(n).or_default();
        i.want = want;
        i.mode = b.modes.get(&n).copied().unwrap_or_default();
    }
    let mac = b.mac.trim();
    if !mac.is_empty() {
        let m = crate::nxos::mac(mac).ok_or_else(|| format!("bad MAC {mac}"))?;
        let g = d.ifs.entry(Net::G).or_default();
        if g.seen == 0 {
            g.mac = m;
        }
    }
    d.ifs.retain(|_, i| !i.is_empty());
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
        if let Some(m) = d
            .ifs
            .get(&Net::G)
            .map(|i| i.mac.clone())
            .filter(|m| !m.is_empty())
        {
            if inv
                .devices
                .iter()
                .any(|x| x.ifs.values().any(|i| i.mac == m))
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
            for i in d.ifs.values() {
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
    net: Option<Net>,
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
            net: self.net.unwrap_or(Net::A),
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
            let d = inv.get(&e.key);
            json!({ "device": e.key, "name": e.name, "id": e.id, "reserved": [r.start(), r.end()], "runs": e.runs, "count": e.count(),
                    "mac": d.map(|d| d.mac()).unwrap_or(""), "ip": d.map(|d| d.mgmt_ip()).unwrap_or(""),
                    "gaps": gaps.iter().filter(|g| g.device.as_deref() == Some(e.key.as_str())).count() })
        })
        .collect();
    let rows: BTreeMap<&str, Vec<plan::Row>> = em
        .iter()
        .map(|e| (e.key.as_str(), plan::rows(e, &used, &seen_set)))
        .collect();
    let taken: BTreeSet<u32> = em.iter().flat_map(|e| e.reserved()).collect();
    let free = (1..=254).find(|i| !taken.contains(i)).unwrap_or(0);
    let candidates: Vec<Value> = inv
        .devices
        .iter()
        .filter(|d| !(d.st2110 && d.id2110 > 0) && d.kind != "sw")
        .map(|d| json!({ "id": d.id, "name": d.title(), "mac": d.mac(), "ip": d.mgmt_ip() }))
        .collect();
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
    part: u8,
    count: u32,
}

/// Les adresses des flux qu'on ajouterait, et ce qui ne va pas.
fn preview_of(inv: &Inventory, device: &str, part: u8, count: u32) -> Result<Value, String> {
    let d = inv.get(device).ok_or("no such device")?;
    if multicast::family(part).is_none() {
        return Err(format!("unknown ST 2110 part {part}"));
    }
    let e = multicast::Emitter {
        key: d.id.clone(),
        name: d.title(),
        id: d.id2110,
        runs: d.flows.clone(),
    };
    let from = e.next(part);
    let count = count.clamp(1, 5000);
    let mut rows = Vec::new();
    let mut error = None;
    let mut ids = BTreeSet::new();
    let mut issues = Vec::new();
    for n in from..from + count {
        match multicast::address(d.id2110, part, n) {
            Ok(x) => {
                ids.insert(x.id as u32);
                for i in multicast::check(x.a, Some(x.b), x.port, part) {
                    if !issues.contains(&i) {
                        issues.push(i);
                    }
                }
                if rows.len() < 50 {
                    rows.push(json!({ "n": n, "a": x.a, "b": x.b, "port": x.port }));
                }
            }
            Err(multicast::ConvError::Id(id)) => {
                error = Some(json!({ "id": id }));
                break;
            }
            Err(e) => return Err(e.to_string()),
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
        json!({ "from": from, "count": count, "rows": rows, "error": error, "clash": clash, "issues": issues, "reserve": if hi > lo { Some([lo, hi]) } else { None } }),
    )
}

async fn preview(
    State(s): State<Arc<App>>,
    me: User,
    Query(q): Query<PreviewQ>,
) -> ApiResult<Json<Value>> {
    see(&s, &me)?;
    let inv = s.inv.read().unwrap();
    preview_of(&inv, &q.device, q.part, q.count)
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

#[derive(Deserialize)]
struct FlowsIn {
    device: String,
    part: u8,
    count: u32,
}

/// Ajoute des flux à un émetteur, si leurs adresses sont libres.
fn add_checked(s: &App, device: &str, part: u8, count: u32) -> ApiResult<()> {
    let _w = s.write.lock().unwrap();
    let mut inv = s.inv.write().unwrap();
    let d = inv
        .get(device)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such device"))?;
    if !(d.st2110 && d.id2110 > 0) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "this device has no ST 2110 ID",
        ));
    }
    let p = preview_of(&inv, device, part, count).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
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
    let d = inv.devices.iter_mut().find(|x| x.id == device).unwrap();
    multicast::add(&mut d.flows, part, count);
    Ok(())
}

async fn add_flows(
    State(s): State<Arc<App>>,
    me: User,
    Json(b): Json<FlowsIn>,
) -> ApiResult<Json<Value>> {
    manage(&s, &me)?;
    add_checked(&s, &b.device, b.part, b.count.clamp(1, 5000))?;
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
            }
            .next(part)
        };
        if n >= next {
            add_checked(&s, &device, part, n - next + 1)?;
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
    use crate::{inventory::Iface, multicast::Run};

    fn inv() -> Inventory {
        let mut inv = Inventory::default();
        inv.devices.push(Device {
            id: "mix".into(),
            name: "Mélangeur".into(),
            st2110: true,
            id2110: 30,
            flows: vec![Run {
                part: 30,
                count: 300,
            }],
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
            ifs: [(
                Net::G,
                Iface {
                    mac: "08:00:46:a1:01:19".into(),
                    ip: "10.0.0.118".into(),
                    seen: 5,
                    ..Iface::default()
                },
            )]
            .into_iter()
            .collect(),
            ..Device::default()
        });
        inv
    }

    #[test]
    fn previews() {
        let inv = inv();
        let p = preview_of(&inv, "mix", 30, 2).unwrap();
        assert_eq!(p["from"], 301);
        assert_eq!(p["rows"][0]["a"], "239.31.31.47");
        assert!(p["clash"].as_array().unwrap().is_empty());
        // Au-delà de 508 flux, l'ID 32 (celui de CAM) serait pris.
        let p = preview_of(&inv, "mix", 30, 300).unwrap();
        assert_eq!(p["clash"], json!([32]));
        assert_eq!(p["reserve"], json!([31, 32]));
        let mut inv2 = inv.clone();
        inv2.devices[0].id2110 = 254;
        let p = preview_of(&inv2, "mix", 30, 1).unwrap();
        assert_eq!(p["error"], json!({ "id": 255 }));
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
            want: [
                (Net::G, "10.0.0.35".into()),
                (Net::A, "192.168.10.35".into()),
            ]
            .into_iter()
            .collect(),
            ..DeviceIn::default()
        };
        // L'ID 31 est réservé au mélangeur.
        assert_eq!(apply(&mut d, b, &inv), Err("ID 31 already taken".into()));
        let b = DeviceIn {
            name: "CAM 5".into(),
            kind: "cam".into(),
            st2110: false,
            id2110: 33,
            want: [(Net::A, "192.168.10.35".into())].into_iter().collect(),
            ..DeviceIn::default()
        };
        apply(&mut d, b, &inv).unwrap();
        assert_eq!((d.name.as_str(), d.id2110, d.known), ("CAM 5", 0, true));
        // Pas ST 2110 : pas d'IP voulue sur les réseaux média.
        assert!(!d.ifs.contains_key(&Net::A));
        let b = DeviceIn {
            want: [(Net::G, "10.0.0".into())].into_iter().collect(),
            ..DeviceIn::default()
        };
        assert!(apply(&mut d, b, &inv).is_err());
    }
}
