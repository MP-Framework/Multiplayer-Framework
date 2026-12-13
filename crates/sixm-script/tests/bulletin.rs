use sixm_script::{Limits, Vm};
use std::{cell::Cell, rc::Rc};

#[test]
fn late_clients_only_receive_unexpired_time_once() {
    let server = Vm::new("bulletin", Limits::SERVER, |_| {}).unwrap();
    let clock = Rc::new(Cell::new(0.0));
    let tick = clock.clone();
    server.function("", "now", move |_, ()| Ok(tick.get())).unwrap();
    let client = Vm::new("bulletin", Limits::CLIENT, |_| {}).unwrap();
    let shown = Rc::new(Cell::new(0));
    let count = shown.clone();
    client.function("ui", "card", move |_, (text, title, kind, left): (String, String, String, i32)| {
        assert_eq!((text.as_str(), title.as_str(), kind.as_str(), left),
                   ("Gate opens soon", "Depot", "warning", 250));
        count.set(count.get() + 1);
        Ok(true)
    }).unwrap();
    client.load("client.luau", include_str!("../../../examples/bulletin/client.luau")).unwrap();
    server.function("net", "emit", move |_, (id, event, text, title, kind, left):
        (u32, String, String, String, String, i32)| {
        assert_eq!(id, 7);
        assert!(client.fire_net(&event, None,
            &[text.into(), title.into(), kind.into(), left.into()]).is_empty());
        Ok(())
    }).unwrap();
    server.load("server.luau", include_str!("../../../examples/bulletin/server.luau")).unwrap();
    clock.set(14.75);
    for _ in 0..2 {
        assert!(server.fire_net("bulletin:ready", Some(7), &[]).is_empty());
    }
    clock.set(15.0);
    assert!(server.fire_net("bulletin:ready", Some(8), &[]).is_empty());
    assert_eq!(shown.get(), 1);
}
