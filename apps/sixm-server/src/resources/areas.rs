//! Server-only logical areas; visible shapes remain unavailable.
use super::registry::{Owner, Scope};
use larp_net::server::Handle;
use mlua::{Lua, Value, Variadic};
use sixm_script::Vm;
use std::{cell::Cell, rc::Rc};
type Answer<T> = Result<T, &'static str>;
fn number(v: &Value) -> Answer<f64> {
    match v {
        Value::Integer(i) => Ok(*i as f64),
        Value::Number(x) if x.is_finite() => Ok(*x),
        _ => Err("invalid"),
    }
}
fn id(v: &Value) -> Answer<u32> {
    let n = number(v)?;
    if !(0.0..=u32::MAX as f64).contains(&n) || n.fract() != 0. {
        return Err("invalid");
    }
    Ok(n as u32)
}
fn text(v: &Value) -> Answer<String> {
    let Value::String(s) = v else {
        return Err("invalid");
    };
    if s.as_bytes().len() > 160 {
        return Err("invalid");
    }
    Ok(s.to_str().map_err(|_| "invalid")?.to_string())
}
fn vector(v: &Value) -> Answer<[f32; 3]> {
    let Value::Table(t) = v else {
        return Err("invalid");
    };
    if t.clone().pairs::<Value, Value>().take(4).count() != 3 {
        return Err("invalid");
    }
    let mut a = [0.; 3];
    for (i, key) in ["x", "y", "z"].iter().enumerate() {
        let n = number(&t.raw_get::<Value>(*key).map_err(|_| "invalid")?)?;
        if n.abs() > 100000. {
            return Err("invalid");
        }
        a[i] = n as f32;
    }
    Ok(a)
}
fn scope(v: &Value, h: &Handle) -> Answer<Scope> {
    let Value::Table(t) = v else {
        return Err("invalid");
    };
    let mut pairs = t.pairs::<Value, Value>();
    let (k, v) = pairs.next().ok_or("invalid")?.map_err(|_| "invalid")?;
    if pairs.next().is_some() {
        return Err("invalid");
    }
    match text(&k)?.as_str() {
        "all" if matches!(v, Value::Boolean(true)) => Ok(Scope::All),
        "zone" => Ok(Scope::Zone(id(&v)?)),
        "player" => {
            let p = h.map_viewer(id(&v)?).ok_or("missing")?;
            Ok(Scope::Private {
                player: p.id,
                session: p.session,
                view: p.view,
                zone: p.zone,
            })
        }
        _ => Err("invalid"),
    }
}
fn string(lua: &Lua, s: &str) -> Answer<Value> {
    Ok(Value::String(lua.create_string(s).map_err(|_| "limit")?))
}
// Never substitute companion blips or the player's personal waypoint.
fn unavailable() -> Answer<Value> {
    Err("unavailable")
}
fn run(lua: &Lua, o: &Owner, h: &Handle, name: &str, args: &[Value]) -> Answer<Value> {
    o.charge(matches!(name, "area" | "move" | "remove" | "watch"))?;
    match (name, args) {
        ("area", [s, v, r, m]) => {
            let radius = number(r)?;
            if !(0.5..=100.).contains(&radius) {
                return Err("invalid");
            }
            let key = o.create(scope(s, h)?, vector(v)?, radius as f32, &text(m)?)?;
            string(lua, &key).inspect_err(|_| {
                let _ = o.change(&key, None);
            })
        }
        ("inside", [k, p]) => {
            let key = text(k)?;
            let r = o.get(&key)?;
            let p = h.map_viewer(id(p)?).ok_or("missing")?;
            Ok(Value::Boolean(
                r.scope.visible(p) && p.pos.is_some() && o.world.inside(&key, p, r.rev),
            ))
        }
        ("inspect", [k]) => {
            let r = o.get(&text(k)?)?;
            let s = match r.scope {
                Scope::All => serde_json::json!({"all":true}),
                Scope::Zone(z) => serde_json::json!({"zone":z}),
                Scope::Private { player, .. } => {
                    if !h.map_viewer(player).is_some_and(|p| r.scope.visible(p)) {
                        return Err("stale");
                    }
                    serde_json::json!({"player":player})
                }
            };
            let [x, y, z] = r.pos;
            sixm_script::to_lua(lua,&serde_json::json!({"kind":"area","scope":s,"pos":{"x":x,"y":y,"z":z},"mode":r.mode,"radius":r.radius,"rev":r.rev,"status":"logical"})).map_err(|_|"limit")
        }
        ("move", [k, v]) => {
            o.change(&text(k)?, Some(vector(v)?))?;
            Ok(Value::Boolean(true))
        }
        ("remove", [k]) => {
            o.change(&text(k)?, None)?;
            Ok(Value::Boolean(true))
        }
        ("watch", [event, Value::Function(f)]) => {
            let kind = match text(event)?.as_str() {
                "enter" => "enter",
                "exit" => "exit",
                _ => return Err("invalid"),
            };
            if !lua
                .named_registry_value::<Value>(kind)
                .is_ok_and(|v| matches!(v, Value::Nil))
            {
                return Err("busy");
            }
            let live = Rc::new(Cell::new(false));
            let owner = o.clone();
            let off = lua
                .create_function(move |lua, (): ()| {
                    if !live.replace(true) {
                        lua.set_named_registry_value(kind, Value::Nil)?;

                        let _ = owner.watch(false);
                    }
                    Ok(())
                })
                .map_err(|_| "limit")?;
            o.watch(true)?;
            if lua.set_named_registry_value(kind, f.clone()).is_err() {
                let _ = o.watch(false);
                return Err("limit");
            }
            Ok(Value::Function(off))
        }
        ("supports", [p, k]) if text(k)? == "map" => Ok(Value::Boolean(
            h.map_viewer(id(p)?).ok_or("missing")?.bits & larp_net::world::MAP != 0,
        )),
        ("marker", [s, target, style]) => {
            scope(s, h)?;
            match target {
                Value::Table(_) => {
                    vector(target)?;
                }
                Value::String(_) => {
                    if text(target)?.is_empty() {
                        return Err("invalid");
                    }
                }
                _ => {
                    h.map_viewer(id(target)?).ok_or("missing")?;
                }
            }
            let Value::Table(t) = style else {
                return Err("invalid");
            };
            if t.pairs::<Value, Value>().take(4).count() != 3 {
                return Err("invalid");
            }
            for key in ["icon", "colour", "label"] {
                let value = text(&t.raw_get::<Value>(key).map_err(|_| "invalid")?)?;
                if value.is_empty()
                    || if key == "label" {
                        value.len() > 96 || value.chars().any(char::is_control)
                    } else {
                        !super::good_name(&value)
                    }
                {
                    return Err("invalid");
                }
            }
            unavailable()
        }
        ("place", [s, v, r, m]) => {
            scope(s, h)?;
            vector(v)?;
            if !(0.5..=100.).contains(&number(r)?)
                || !matches!(text(m)?.as_str(), "any" | "walk" | "drive")
            {
                return Err("invalid");
            }
            unavailable()
        }
        ("route", [p, k]) => {
            h.map_viewer(id(p)?).ok_or("missing")?;
            if text(k)?.is_empty() {
                return Err("invalid");
            }
            unavailable()
        }
        _ => Err("invalid"),
    }
}
pub(super) fn bind(vm: &Vm, owner: Owner, h: Handle) -> Result<(), String> {
    for name in [
        "watch", "area", "inside", "inspect", "move", "remove", "supports", "marker", "place",
        "route",
    ] {
        let o = owner.clone();
        let handle = h.clone();

        vm.function("world", name, move |lua, args: Variadic<Value>| {
            match run(lua, &o, &handle, name, &args) {
                Ok(v) => Ok((v, None)),
                Err(e) => Ok((Value::Nil, Some(e))),
            }
        })?;
    }
    Ok(())
}
#[test]
fn input_checks() {
    let l = Lua::new();
    let v = l.create_table().unwrap();
    for k in ["x", "y", "z"] {
        v.raw_set(k, 0).unwrap();
    }
    assert_eq!(vector(&Value::Table(v.clone())), Ok([0.; 3]));
    v.raw_set("other", 1).unwrap();
    assert!(vector(&Value::Table(v)).is_err());
    assert!(id(&Value::Number(1.5)).is_err());
    assert!(id(&Value::Number(-1.)).is_err());
    assert!(number(&Value::Number(f64::NAN)).is_err());
}
