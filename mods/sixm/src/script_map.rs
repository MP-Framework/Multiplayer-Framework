//! No native calls until display, ownership and removal are measured.
pub(crate) fn refresh(view: Option<&larp_net::View>) {
    let page = view.and_then(|v| v.map_snapshot.page());
    let _ = display(page);
}
fn display(page: Option<&larp_net::world::Page>) -> Result<(), &'static str> {
    if page.is_some_and(|p| !p.records.is_empty()) {
        return Err("unavailable");
    }
    Ok(())
}
