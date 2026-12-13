//! Read-only paint diagnostics for the Xbox 1.0.2.1 title.
//! An empty mod slot does not describe factory paint or prove a missing kit.
use larp_mod_api::{Args, Guid, Mod, game};

const SLOT_ITEM: u64 = 0x5F92584040AFFA8B;
const CATALOG_PAINT: u64 = 0xCC9674C536710C5C;
const COMPONENT_PROBE: u64 = 0x219079AB3CB207EC;
const PAINT_SLOTS: [u32; 4] = [0xFDB508CB, 0x96853611, 0x5A3D8325, 0x32A87BF6];

fn slot_label(value: Option<u32>) -> String {
    match value {
        Some(0) => "no item".into(),
        Some(u32::MAX) | None => "unreadable".into(),
        Some(id) => format!("{id:08x}"),
    }
}

/// Read-only catalog check. This resolves a fitted item to its catalog RGB;
/// it is not a rendered colour read or proof that the item fits a replica.
pub(super) fn catalog_rgb(m: &Mod, id: u32) -> Option<[u8; 3]> {
    let (mut r, mut g, mut b) = (u32::MAX, u32::MAX, u32::MAX);
    let reply = m.call(CATALOG_PAINT, &Args::new().uint(id)
        .ptr(&mut r).ptr(&mut g).ptr(&mut b))?;
    if reply.0[0] != 1 { return None; }
    Some([r.try_into().ok()?, g.try_into().ok()?, b.try_into().ok()?])
}

fn active_title(m: &Mod) -> bool {
    // This exact native's local stub was checked against the 1.0.2.1 image.
    // Any host that does not expose it leaves the probe disabled.
    m.native_exists(SLOT_ITEM)
}

#[derive(Debug, PartialEq, Eq)]
enum Target { Own, Player(u32), Object(u32) }

fn target(input: Option<&str>) -> Result<Target, String> {
    let Some(input) = input else { return Ok(Target::Own) };
    let (id, make): (&str, fn(u32) -> Target) = match input.strip_prefix('@') {
        Some(id) => (id, Target::Object),
        None => (input.strip_prefix('#').unwrap_or(input), Target::Player),
    };
    id.parse::<u32>().ok().filter(|id| *id != 0).map(make)
        .ok_or_else(|| "paint [#player ID|@object ID]".into())
}

fn resolve(m: &Mod, target: &Target) -> Result<(Guid, Option<u64>), String> {
    match *target {
        Target::Own => game::player_ped(m)
            .and_then(|ped| crate::world::vehicle_of(m, ped))
            .map(|car| (car, None))
            .ok_or_else(|| "Get into the car first, or use paint #player or paint @object.".into()),
        Target::Player(id) => crate::puppets::player_car(id).map(|car| (car, None))
            .ok_or_else(|| format!("Player #{id} has no bound car on this client.")),
        Target::Object(id) => crate::net::view().as_ref()
            .and_then(|view| crate::objects::paint_vehicle(view, id))
            .map(|(car, model)| (car, Some(model)))
            .ok_or_else(|| format!("Object @{id} has no bound vehicle on this client.")),
    }
}

pub(super) fn report(m: &Mod, input: Option<&str>) -> Result<String, String> {
    if !active_title(m) {
        return Err("This runner does not expose the vehicle paint slot reader.".into());
    }
    let target = target(input)?;
    let (car, expected) = resolve(m, &target)?;
    if crate::world::existence(m, car) != Some(true) {
        return Err("The vehicle is not available on this client.".into());
    }
    let model = crate::world::model_of(m, car).ok_or("Vehicle model unreadable.")?;
    if expected.is_some_and(|expected| expected != model) {
        return Err("Bound vehicle model no longer matches the shared object.".into());
    }
    let catalog = crate::paint_factory::catalog_supported() && m.native_exists(CATALOG_PAINT);
    let [primary, secondary, third, accent] = PAINT_SLOTS.map(|slot| {
        let item = m.call(SLOT_ITEM, &Args::new().guid(car).uint(slot)).map(|r| r.uint());
        let label = slot_label(item);
        if !catalog { return label; }
        match item {
            Some(id) if id != 0 && id != u32::MAX => match catalog_rgb(m, id) {
                                Some([r, g, b]) => {
                    let slot_check = if crate::paint_factory::catalog_slot(id) == Some(slot) { "slot ok" } else { "slot unknown" };
                    format!("{label}(#{r:02x}{g:02x}{b:02x}; {slot_check})")
                }
                None => format!("{label}(no catalog RGB)"),
            },
            _ => label,
        }
    });
    // Positive only: the exact title's read-only path resolves the same
    // component as the fitted-item writer, null-checks it, then reads a flag.
    // False conflates missing component with a nonzero flag; not permission to
    // write, and a true result does not establish a compatible paint slot.
    let component = if crate::pool::title().is_some()
        && m.native_exists(COMPONENT_PROBE)
        && m.call(COMPONENT_PROBE, &Args::new().guid(car)).is_some_and(|r| r.0[0] == 1)
    { "confirmed" } else { "unknown" };

    let factory = crate::paint_factory::factory_selector(car)
        .map_or_else(|| "unknown".to_owned(), |value| format!("{value} (selector)"));

    Ok(format!("Paint {model:016x}: factory={factory}, primary={primary}, secondary={secondary}, third={third}, accent={accent}, mod component={component}; no item doesn't identify factory paint."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_object_and_player_targets_stay_distinct() {
        assert_eq!(target(None), Ok(Target::Own));
        assert_eq!(target(Some("25")), Ok(Target::Player(25)));
        assert_eq!(target(Some("#25")), Ok(Target::Player(25)));
        assert_eq!(target(Some("@25")), Ok(Target::Object(25)));
        for input in ["@", "@0", "@#1", "#", "##1", "-1", "4294967296"] {
            assert!(target(Some(input)).is_err(), "{input}");
        }
    }

    #[test]
    fn empty_or_unreadable_is_not_a_paint_item() {
        assert_eq!(slot_label(Some(0)), "no item");
        assert_eq!(slot_label(None), "unreadable");
        assert_eq!(slot_label(Some(u32::MAX)), "unreadable");
        assert_eq!(slot_label(Some(0xc10c80aa)), "c10c80aa");
    }
}

/// Read a complete supported fitted paint snapshot. No unknown value is
/// serialized as a colour and no game pointer is sent.
pub(super) fn capture(m: &Mod, car: Guid, model: u64) -> Option<larp_net::VehiclePaint> {
    if !active_title(m) || crate::world::model_of(m, car) != Some(model) { return None; }
    let kit = crate::paint_factory::fitted_kit(car)?;
    let mut slots = [0; 4];
    for (out, slot) in slots.iter_mut().zip(PAINT_SLOTS) {
        *out = m.call(SLOT_ITEM, &Args::new().guid(car).uint(slot))?.uint();
        if *out == 0 || *out == u32::MAX { return None; }
    }
    Some(larp_net::VehiclePaint { kit, slots })
}
#[derive(Default)]
pub(super) struct Playback {
    wanted: Option<(Guid, larp_net::VehiclePaint)>,
    next: Option<std::time::Instant>,
    tried: u8,
    check: Option<(usize, u32)>,
}

impl Playback {
    /// First pass: only manual remote replicas, only a positively confirmed
    /// parked and empty car and matching equipped kit. Attempt each validated
    /// slot at most once per snapshot and local native vehicle lifetime.
    pub(super) fn apply(&mut self, m: &Mod, car: Guid, model: u64, paint: larp_net::VehiclePaint) {
        use larp_mod_api::natives as n;
        use std::time::{Duration, Instant};
        const APPLY: u64 = 0xF8D9720AB9633C40;
        if self.wanted != Some((car, paint)) {
            *self = Self { wanted: Some((car, paint)), ..Self::default() };
        }
        let now = Instant::now();
        if (self.tried == 15 && self.check.is_none()) || self.next.is_some_and(|at| now < at) { return; }
        self.next = Some(now + Duration::from_secs(1));
        if !crate::paint_factory::writer_supported()
            || ![APPLY, CATALOG_PAINT, SLOT_ITEM].into_iter().all(|id| m.native_exists(id))
            || crate::world::existence(m, car) != Some(true)
            || crate::world::model_of(m, car) != Some(model)
        { return; }
        let speed = m.call(n::GET_ENTITY_SPEED, &Args::new().guid(car)).map(|r| r.float());
        let count = m.call(n::GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS, &Args::new().guid(car))
            .map(|r| r.int()).and_then(crate::world::capped_passengers);
        if !speed.is_some_and(|v| (0.0..0.15).contains(&v))
            || !count.is_some_and(|n| (-1..n).all(|seat| crate::world::seat_occupant(m, car, seat) == Some(None)))
            || crate::paint_factory::fitted_kit(car) != Some(paint.kit)
        { return; }
        if let Some((slot, expected)) = self.check.take() {
            let readback = m.call(SLOT_ITEM, &Args::new().guid(car).uint(PAINT_SLOTS[slot])).map(|r| r.uint());
            let result = if readback == Some(expected) { "matched" } else { "not_matched" };
            m.log(&format!("ev=car_paint_readback model={model:016x} slot={slot} result={result}"));
        }
        for (index, (slot, item)) in PAINT_SLOTS.into_iter().zip(paint.slots).enumerate() {
            let bit = 1 << index;
            if self.tried & bit != 0 { continue; }
            let Some(current) = m.call(SLOT_ITEM, &Args::new().guid(car).uint(slot)).map(|r| r.uint())
                .filter(|r| *r != 0 && *r != u32::MAX)
            else { continue; };
            if current == item {
                self.tried |= bit;
                continue;
            }
            // Validate both slot and paint trait in the local catalog. Never
            // enqueue an item merely because a peer labels it as paint.
            if crate::paint_factory::catalog_slot(item) != Some(slot) || catalog_rgb(m, item).is_none() { continue; }
            self.tried |= bit;
            if m.call(APPLY, &Args::new().guid(car).uint(item)).is_some() {
                self.check = Some((index, item));
            }
            break;
        }
    }
}