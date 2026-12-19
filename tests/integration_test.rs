// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use mintnanny::sigmananny::{FilterAction, FilterCategory, FilterRule};

#[test]
fn filter_rule_enable_disable_toggle() {
    // Arrange
    let mut rule = FilterRule::new(
        "r1".to_string(),
        FilterCategory::AdultContent,
        "example.invalid".to_string(),
        FilterAction::Block,
        "Block test domain".to_string(),
    );

    // Act & Assert
    assert!(rule.is_enabled());
    rule.disable();
    assert!(!rule.is_enabled());
    rule.enable();
    assert!(rule.is_enabled());
}
