//! Synthesizing input events. Everything posted here carries [`TAG`] in the source user-data
//! field so the tap recognizes and ignores it.

use super::keys::{self, KeyStroke};
use crate::model::Button;
use crate::scroll::Phase;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, EventField, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use objc2_app_kit::{NSEvent, NSEventType};
use objc2_foundation::NSPoint;
use std::ffi::c_void;

/// "OWMF": marks events this module posted.
pub const TAG: i64 = 0x4F57_4D46;

/// `kCGScrollWheelEventScrollPhase` / `kCGScrollWheelEventMomentumPhase`.
const SCROLL_PHASE_FIELD: u32 = 99;
const MOMENTUM_PHASE_FIELD: u32 = 123;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventPost(tap: CGEventTapLocation, event: *const c_void);
    fn CGEventSetIntegerValueField(event: *const c_void, field: u32, value: i64);
}

fn source() -> Option<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()
}

fn post_tagged(event: &CGEvent) {
    event.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, TAG);
    event.post(CGEventTapLocation::Session);
}

/// Current pointer position in global display coordinates.
pub fn pointer_location() -> Option<CGPoint> {
    CGEvent::new(source()?).ok().map(|e| e.location())
}

/// `CGScrollPhase` and `CGMomentumScrollPhase` field values of a frame phase.
pub fn phase_fields(phase: Phase) -> (i64, i64) {
    match phase {
        Phase::Began => (1, 0),
        Phase::Changed => (2, 0),
        Phase::Ended => (4, 0),
        Phase::MomentumBegan => (0, 1),
        Phase::Momentum => (0, 2),
        Phase::MomentumEnded => (0, 3),
    }
}

/// Phases that must be delivered even when the rounded delta is zero.
pub fn is_boundary(phase: Phase) -> bool {
    !matches!(phase, Phase::Changed | Phase::Momentum)
}

/// Whole pixels to post now, carrying the fraction to the next frame so slow smooth scrolling
/// does not lose motion to rounding.
#[derive(Debug, Default)]
pub struct Carry {
    x: f64,
    y: f64,
}

impl Carry {
    pub fn take(&mut self, dx: f64, dy: f64) -> (i32, i32) {
        self.x += dx;
        self.y += dy;
        let (ix, iy) = (self.x.round(), self.y.round());
        self.x -= ix;
        self.y -= iy;
        (ix as i32, iy as i32)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// One pixel scroll event.
#[derive(Debug, Clone, Copy)]
pub struct ScrollPost {
    pub dx: i32,
    pub dy: i32,
    /// `None` posts a plain wheel-style event without gesture phases.
    pub phase: Option<Phase>,
    pub flags_clear: u64,
    pub flags_set: u64,
}

pub fn scroll(post: &ScrollPost) {
    let Some(source) = source() else { return };
    let Ok(event) =
        CGEvent::new_scroll_event(source, ScrollEventUnit::PIXEL, 2, post.dy, post.dx, 0)
    else {
        return;
    };
    if let Some(phase) = post.phase {
        let (scroll_phase, momentum_phase) = phase_fields(phase);
        event.set_integer_value_field(SCROLL_PHASE_FIELD, scroll_phase);
        event.set_integer_value_field(MOMENTUM_PHASE_FIELD, momentum_phase);
    }
    let flags = (event.get_flags().bits() & !post.flags_clear) | post.flags_set;
    event.set_flags(CGEventFlags::from_bits_retain(flags));
    post_tagged(&event);
}

/// A mouse button press or release at the pointer.
pub fn click(button: Button, down: bool) {
    let Some(source) = source() else { return };
    let Some(at) = pointer_location() else { return };
    let kind = keys::button_kind(button);
    let event_type = if down { kind.down } else { kind.up };
    let Ok(event) = CGEvent::new_mouse_event(source, event_type, at, kind.cg_button) else {
        return;
    };
    if button > 1 {
        event.set_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER, i64::from(button));
    }
    event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, 1);
    post_tagged(&event);
}

pub fn full_click(button: Button) {
    click(button, true);
    click(button, false);
}

pub fn key(stroke: KeyStroke, down: bool) {
    let Some(source) = source() else { return };
    let Ok(event) = CGEvent::new_keyboard_event(source, stroke.code, down) else {
        return;
    };
    event.set_flags(CGEventFlags::from_bits_retain(stroke.flags));
    post_tagged(&event);
}

pub fn key_press(stroke: KeyStroke) {
    key(stroke, true);
    key(stroke, false);
}

/// Press or release of the Fn/Globe key as the flags-changed event the keyboard sends.
pub fn fn_key(down: bool) {
    let Some(source) = source() else { return };
    let Ok(event) = CGEvent::new_keyboard_event(source, keys::KEY_FN, down) else {
        return;
    };
    event.set_type(CGEventType::FlagsChanged);
    let flags = if down { keys::SECONDARY_FN } else { 0 };
    event.set_flags(CGEventFlags::from_bits_retain(flags));
    post_tagged(&event);
}

/// A HID auxiliary key (media, volume, brightness) as an `NSSystemDefined` event, subtype 8.
/// Returns `false` when the event could not be created.
pub fn aux_key(key: u32, down: bool) -> bool {
    let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::SystemDefined,
        NSPoint::new(0.0, 0.0),
        objc2_app_kit::NSEventModifierFlags::from_bits_retain(keys::aux_modifier_flags(down)),
        0.0,
        0,
        None,
        8,
        keys::aux_data1(key, down),
        -1,
    );
    let Some(cg_event) = event.as_ref().and_then(|e| e.CGEvent()) else {
        return false;
    };
    let raw = objc2::rc::Retained::as_ptr(&cg_event).cast::<c_void>();
    // SAFETY: `raw` is a live CGEvent owned by `cg_event` for the duration of both calls.
    unsafe {
        CGEventSetIntegerValueField(raw, EventField::EVENT_SOURCE_USER_DATA, TAG);
        CGEventPost(CGEventTapLocation::Session, raw);
    }
    true
}

pub fn aux_press(key: u32) -> bool {
    aux_key(key, true) && aux_key(key, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_map_to_cg_fields() {
        assert_eq!(phase_fields(Phase::Began), (1, 0));
        assert_eq!(phase_fields(Phase::Changed), (2, 0));
        assert_eq!(phase_fields(Phase::Ended), (4, 0));
        assert_eq!(phase_fields(Phase::MomentumBegan), (0, 1));
        assert_eq!(phase_fields(Phase::Momentum), (0, 2));
        assert_eq!(phase_fields(Phase::MomentumEnded), (0, 3));
    }

    #[test]
    fn boundary_phases_are_always_posted() {
        assert!(is_boundary(Phase::Began));
        assert!(is_boundary(Phase::MomentumEnded));
        assert!(!is_boundary(Phase::Changed));
        assert!(!is_boundary(Phase::Momentum));
    }

    #[test]
    fn carry_keeps_fractions() {
        let mut carry = Carry::default();
        assert_eq!(carry.take(0.4, 0.0), (0, 0));
        assert_eq!(carry.take(0.4, 0.0), (1, 0));
        assert_eq!(carry.take(0.4, -2.6), (0, -3));
        let total: i32 = (0..10).map(|_| carry.take(0.3, 0.0).0).sum();
        assert_eq!(total, 3);
    }
}
