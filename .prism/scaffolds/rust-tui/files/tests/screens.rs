//! Component test: every registered screen renders into an in-memory terminal.

use {{project_snake}}::screens;

#[test]
fn every_screen_has_a_title_and_a_body() {
    let all = screens::all();
    assert!(!all.is_empty());
    for screen in all {
        assert!(!screen.title().trim().is_empty());
        assert!(!screen.body().trim().is_empty());
    }
}

#[test]
fn the_script_runner_draws_the_first_screen() {
    let text = {{project_snake}}::run_script("", 60, 12);
    assert!(text.lines().count() > 1);
}
