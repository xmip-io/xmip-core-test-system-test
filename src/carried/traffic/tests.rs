use super::*;

#[test]
fn normal_returns_to_quiet_traffic_after_its_peak() {
    let mut ramp = Ramp::new(Stress::Normal);
    let began = ramp.next;
    let free = Headroom::from_free(1.0);
    let windows = (0..125)
        .map(|s| ramp.window(free, began + Duration::from_secs(s)))
        .collect::<Vec<_>>();
    assert!(windows[15] < windows[45] && windows[45] < windows[75]);
    assert!(windows[105] < windows[15]);
    assert_eq!(windows[124], windows[15]);
}

#[test]
fn the_ramp_grows_with_headroom_and_yields_when_its_budget_is_exceeded() {
    let mut ramp = Ramp::new(Stress::Chaos);
    let began = ramp.next;
    let free = Headroom::from_free(1.0);
    let first = ramp.window(free, began);
    let next = ramp.window(free, began + Duration::from_secs(1));
    assert!(next > first);
    let used = Headroom::from_usage(1.0, 0.6);
    let reduced = ramp.window(used, began + Duration::from_secs(2));
    assert!(
        reduced < next,
        "existing test CPU use reduces the offered load"
    );
    assert_eq!(ramp.window(Headroom::from_free(0.0), began), 1);
    let later = began + Duration::from_secs(3);
    assert_eq!(ramp.window(free, later), 2, "recovery ramps, never jumps");
}
