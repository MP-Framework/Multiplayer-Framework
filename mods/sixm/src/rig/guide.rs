//! Single-axis walkthrough. Draft changes stay separate until the last step.
//! Record native integers for diagnostics, never local identifiers or key choices.
use super::*;
use sixm_egui::egui::{self, Ui};

#[derive(Clone, Debug)]
struct Travel {
    low: i32,
    high: i32,
    rest: i32,
}
pub(super) struct Guide {
    base: Frame,
    draft: Profile,
    step: usize,
    measured: Vec<Vec<Travel>>,
    saved: bool,
}

const PROMPTS: [&str; 6] = [
    "Turn all the way left and hold.",
    "Turn all the way right and hold.",
    "Centre the wheel. Leave both feet off the pedals.",
    "Press the gas all the way down.",
    "Release the gas. Press the brake all the way down.",
    "Release the brake. Press the clutch, or skip it.",
];

impl Guide {
    pub(super) fn start(base: &Frame, profile: &Profile) -> Self {
        let measured = base
            .devices
            .iter()
            .map(|d| {
                d.counts
                    .iter()
                    .map(|&v| Travel {
                        low: v,
                        high: v,
                        rest: v,
                    })
                    .collect()
            })
            .collect();
        Self {
            base: base.clone(),
            draft: profile.clone(),
            measured,
            step: 0,
            saved: false,
        }
    }

    pub(super) fn matches(&self, f: &Frame) -> bool {
        if f.generation != self.base.generation {
            return false;
        }
        // Only an accepted step owns a device. Other controllers can sleep,
        // disappear or reconnect without losing the wheel or pedal measurements.
        (0..4).all(|a| {
            let used = if a == 0 {
                self.step > 0
            } else {
                self.step > a + 2
            };
            if !used {
                return true;
            }
            let Some(binding) = &self.draft.bindings[a] else {
                return true;
            };
            self.base
                .device(&binding.id)
                .zip(f.device(&binding.id))
                .is_some_and(|(old, new)| old.epoch == new.epoch)
        })
    }
    fn observe(&mut self, f: &Frame) {
        // Newly available devices get their own rest sample. Keep this bounded
        // by this frame's device count, even after many unrelated hotplugs.
        let mut devices = Vec::new();
        let mut travel = Vec::new();
        for d in &f.devices {
            if let Some(n) = self
                .base
                .devices
                .iter()
                .position(|old| old.id == d.id && old.epoch == d.epoch)
            {
                devices.push(self.base.devices[n].clone());
                travel.push(self.measured[n].clone());
            } else {
                devices.push(d.clone());
                travel.push(
                    d.counts
                        .iter()
                        .map(|&v| Travel {
                            low: v,
                            high: v,
                            rest: v,
                        })
                        .collect(),
                );
            }
        }
        self.base.devices = devices;
        self.measured = travel;
        for (n, d) in self.base.devices.iter().enumerate() {
            if let Some(current) = f.device(&d.id) {
                for (summary, &raw) in self.measured[n].iter_mut().zip(&current.counts) {
                    summary.low = summary.low.min(raw);
                    summary.high = summary.high.max(raw);
                }
            }
        }
    }

    pub(super) fn axes(&self, d: &Device) -> Vec<serde_json::Value> {
        let Some(n) = self
            .base
            .devices
            .iter()
            .position(|previous| previous.id == d.id && previous.epoch == d.epoch)
        else {
            return vec![];
        };
        self.measured[n].iter().enumerate().map(|(i,v)|{
            let mut steps=vec![];
            for a in 0..4{
                if (a==0 && self.step>0 || a>0 && self.step>a+2) &&
                    self.draft.bindings[a].as_ref().is_some_and(|b|b.id==d.id && b.index==i && !b.button){
                    if a==0{steps.extend_from_slice(&["Left","Right","Centre"][..self.step.min(3)]);}
                    else{steps.push(ACTIONS[a]);}
                }
            }
            serde_json::json!({"axis":d.slots[i]+1,"lowest":v.low,"highest":v.high,"rest":v.rest,"steps":steps})
        }).collect()
    }

    fn choices(&self, f: &Frame) -> Vec<(Binding, f32)> {
        let mut choices = Vec::new();
        for d in &f.devices {
            if !f.unique(d) {
                continue;
            }
            let Some(before) = self.base.device(&d.id) else {
                continue;
            };
            if before.epoch != d.epoch {
                continue;
            }
            for (i, (x, r)) in d.axes.iter().zip(&before.axes).enumerate() {
                // Compare fractions of driver travel before dead zone or curve.
                let moved = (*x - *r).abs();
                if moved < 0.12 {
                    continue;
                }
                let b = Binding {
                    id: d.id.clone(),
                    index: i,
                    button: false,
                    curve: Curve::default(),
                };
                if let Ok(b) = self.calibrated(f, b) {
                    choices.push((b, moved));
                }
            }
        }
        choices.sort_by(|a, b| b.1.total_cmp(&a.1));
        choices
    }
    fn candidate(&self, f: &Frame) -> Result<Binding, &'static str> {
        if matches!(self.step, 1 | 2) {
            let b = self.draft.bindings[0]
                .clone()
                .ok_or("Start with the wheel.")?;
            return self.calibrated(f, b);
        }
        let choices = self.choices(f);
        let Some((b, best)) = choices.first() else {
            return Err("Move one control and hold it.");
        };
        if choices
            .get(1)
            .is_some_and(|(_, second)| *best - *second < 0.1 || *best < 1.2 * (*second))
        {
            return Err("Two controls moved together. Choose one below.");
        }
        Ok(b.clone())
    }
    fn calibrated(&self, f: &Frame, mut b: Binding) -> Result<Binding, &'static str> {
        let x = b
            .raw(f)
            .ok_or("Reconnect the controller and start again.")?;
        let rest = b
            .raw(&self.base)
            .ok_or("Start again with the controls at rest.")?;
        match self.step {
            0 => {
                b.curve.left = Some(x);
                b.curve.rest = Some(rest);
            }
            1 => {
                if (x - rest) * (b.curve.left.unwrap_or(rest) - rest) >= 0.
                    || (x - rest).abs() < 0.12
                {
                    return Err("Turn to the other end.");
                }
                b.curve.full = Some(x);
            }
            2 => {
                if (x - rest).abs() > 0.045 {
                    return Err("Return the wheel to the centre.");
                }
                b.curve.rest = Some(x);
            }
            3..=5 => {
                let action = self.step - 2;
                for n in 0..action {
                    if let Some(prev) = &self.draft.bindings[n]
                        && prev.id == b.id
                        && prev.index == b.index
                    {
                        let split = n == 1
                            && action == 2
                            && (prev.curve.full.unwrap_or(rest) - rest) * (x - rest) < 0.;
                        if !split {
                            return Err("That control is already in use. Release it first.");
                        }
                    }
                }
                b.curve.rest = Some(rest);
                b.curve.full = Some(x);
            }
            _ => return Err("Setup finished."),
        }
        Ok(b)
    }

    fn next(&mut self, b: Binding) {
        self.draft.bindings[self.step.saturating_sub(2)] = Some(b);
        self.step += 1;
    }

    pub(super) fn show(&mut self, ui: &mut Ui, f: &Frame, demo: bool) -> Option<Profile> {
        if self.saved {
            ui.label("Setup complete. Check the bars under More.");
            return None;
        }
        self.observe(f);
        if self.step == 6 {
            let c = &mut self.draft.bindings[0].as_mut()?.curve;
            ui.label("Release the pedals. Enter the total rotation shown in your wheel software.");
            ui.horizontal(|ui| {
                ui.label("Wheel degrees");
                ui.add(egui::DragValue::new(&mut c.rotation).range(0..=2520));
            });
            let released = self.draft.bindings[..4].iter().flatten().all(|b| {
                b.raw(f)
                    .zip(b.curve.rest)
                    .is_some_and(|(x, r)| (x - r).abs() <= 0.045)
            });
            if ui
                .add_enabled(
                    released && c_rotation(&self.draft) >= 90,
                    egui::Button::new(if demo {
                        "Finish practice"
                    } else {
                        "Finish and save"
                    }),
                )
                .clicked()
            {
                let c = &mut self.draft.bindings[0].as_mut()?.curve;
                c.used = c.rotation;
                self.saved = true;
                return Some(self.draft.clone());
            }
            return None;
        }
        ui.heading(format!("{} / 6   {}", self.step + 1, PROMPTS[self.step]));
        let result = self.candidate(f);
        let x = result
            .as_ref()
            .ok()
            .and_then(|b| b.raw(f))
            .or_else(|| {
                if self.step == 1 || self.step == 2 {
                    self.draft.bindings[0].as_ref()?.raw(f)
                } else {
                    None
                }
            })
            .unwrap_or(0.);
        ui.add_sized(
            [ui.available_width(), 30.],
            egui::ProgressBar::new(x).text(format!("{:.1}%", x * 100.)),
        );
        match result {
            Ok(b) => {
                if ui.button("Next").clicked() {
                    self.next(b);
                }
            }
            Err(e) => {
                ui.label(e);
                if !matches!(self.step, 1 | 2) {
                    let choices = self.choices(f);
                    if choices.len() > 1 {
                        for (b, moved) in choices {
                            let Some(d) = f.device(&b.id) else {
                                continue;
                            };
                            ui.add(egui::ProgressBar::new(moved).text(format!(
                                "{} / Axis {}   {:.0}% moved",
                                d.name,
                                d.slots[b.index] + 1,
                                100. * moved
                            )));
                            if ui
                                .push_id((&d.id.local, b.index), |ui| {
                                    ui.button(format!(
                                        "Use axis {} on {}",
                                        d.slots[b.index] + 1,
                                        d.name
                                    ))
                                    .clicked()
                                })
                                .inner
                            {
                                self.next(b);
                                break;
                            }
                        }
                    }
                }
            }
        }
        if self.step == 5 && ui.button("No clutch").clicked() {
            self.draft.bindings[3] = None;
            self.step = 6;
        }
        None
    }
}
fn c_rotation(p: &Profile) -> u16 {
    p.bindings[0].as_ref().map_or(0, |b| b.curve.rotation)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guided_inverted_and_shared_pedals_do_not_take_the_wheel() {
        let mut f = setup::simulated();
        let mut g = Guide::start(&f, &Profile::default());
        for x in [0., 1., 0.5] {
            f.devices[0].axes[0] = x;
            f.devices[0].counts[0] = (x * 100.) as i32;
            g.observe(&f);
            let b = g.candidate(&f).unwrap();
            g.next(b);
        }
        f.devices[1].axes[2] = 0.;
        let gas = g.candidate(&f).unwrap();
        g.next(gas);
        assert!(g.candidate(&f).is_err());
        f.devices[1].axes[2] = 1.;
        let brake = g.candidate(&f).unwrap();
        g.next(brake);
        assert_eq!(
            g.draft.bindings[1].as_ref().unwrap().curve.map(0., false),
            Some(1.)
        );
        assert_eq!(
            g.draft.bindings[2].as_ref().unwrap().curve.map(0., false),
            Some(0.)
        );
        let rows = g.axes(&f.devices[0]);
        assert_eq!(rows[0]["lowest"], 0);
        assert_eq!(rows[0]["highest"], 100);
        assert_eq!(rows[0]["rest"], 50);
        assert_eq!(rows[0]["steps"].as_array().unwrap().len(), 3);
        f.devices[1].epoch += 1;
        assert!(!g.matches(&f));
    }
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    #[test]
    fn unrelated_controller_and_tied_pedals_do_not_restart_setup() {
        let mut f = setup::simulated();
        let mut g = Guide::start(&f, &Profile::default());
        f.devices[0].axes[0] = 0.;
        let b = g.candidate(&f).unwrap();
        g.next(b);
        let pedal = f.devices.pop().unwrap();
        assert!(g.matches(&f));
        g.observe(&f);
        f.devices.push(pedal);
        assert!(g.matches(&f));
        g.observe(&f);
        for x in [1., 0.5] {
            f.devices[0].axes[0] = x;
            let b = g.candidate(&f).unwrap();
            g.next(b);
        }
        f.devices[1].axes[0] = 0.;
        f.devices[1].axes[1] = 0.45;
        assert_eq!(g.candidate(&f).unwrap().index, 0);
        f.devices[1].axes[1] = 0.98;
        assert!(g.candidate(&f).is_err());
        let options = g.choices(&f);
        assert_eq!(options.len(), 2);
        g.next(options[1].0.clone());
        assert_eq!(g.draft.bindings[1].as_ref().unwrap().index, 1);
        f.devices[1].epoch += 1;
        assert!(!g.matches(&f));
    }
}
