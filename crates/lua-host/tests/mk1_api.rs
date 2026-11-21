//! The MK1's pages read their knobs through `ParameterCache:getGenericParameter`, which the
//! MK3's and the Jam's pages do not: `ControlPageEdit` calls it for every knob it draws, so
//! a nil there leaves the MK1's two screens blank. It answers the same knob parameters
//! `getParameterByPosition` does — no scripts needed, so this runs everywhere.
//!
//! (`scripts.rs` holds the behaviour down on a real script set; the MK1's own pages are in
//! Maschine 2.18's resources, which you supply as `--scripts`.)

use deckard_lua_host::state::ControlKnob;
use deckard_lua_host::{Host, Scripts, State};
use mlua::Value;

fn knob(name: &str, section: &str, text: &str) -> Option<ControlKnob> {
    Some(ControlKnob { name: name.into(), section: section.into(), text: text.into(), value: 0.5, ..Default::default() })
}

/// A host with the API installed and no scripts, its eight knobs as the app has them: the
/// first two filled, the rest empty (a page with fewer than eight parameters).
fn host() -> Host {
    let host = Host::new(Scripts::default(), State::new("M1", None)).expect("a host");
    host.state.borrow_mut().control.knobs =
        vec![knob("Cutoff", "Filter", "1.20 kHz"), knob("Resonance", "Filter", "38.0 %"), None, None, None, None, None, None];
    host
}

fn eval(host: &Host, code: &str) -> Value {
    host.lua.load(code).eval().unwrap_or_else(|e| panic!("{code}: {e}"))
}

fn text(host: &Host, code: &str) -> Option<String> {
    eval(host, code).as_string().and_then(|s| s.to_str().ok()).map(|s| s.to_string())
}

#[test]
fn the_generic_parameter_is_the_knob_the_page_draws() {
    let host = host();
    assert_eq!(
        text(&host, "return App:getStateCache():getParameterCache():getGenericParameter(0, false):getSectionName()"),
        Some("Filter".to_string()),
        "the knob's section"
    );

    // The second argument is the pages' own: `true` from the Step pages, `false` elsewhere.
    assert_eq!(
        text(&host, "return App:getStateCache():getParameterCache():getGenericParameter(1, true):getValueString()"),
        Some("38.0 %".to_string()),
        "the knob's value as the app shows it"
    );
}

#[test]
fn a_page_with_fewer_parameters_has_no_parameter_there() {
    let host = host();
    let empty = eval(&host, "return App:getStateCache():getParameterCache():getGenericParameter(2, false)");
    assert!(matches!(empty, Value::Nil), "knob 3 of this page is empty, not a parameter: {empty:?}");
}

#[test]
fn two_handles_to_one_knob_are_the_same_parameter() {
    let host = host();
    let same = eval(
        &host,
        "local c = App:getStateCache():getParameterCache() return c:getGenericParameter(0, false):isParameterEqual(c:getGenericParameter(0, true))",
    );
    assert_eq!(same.as_boolean(), Some(true), "one knob, read twice");

    let other = eval(
        &host,
        "local c = App:getStateCache():getParameterCache() return c:getGenericParameter(0, false):isParameterEqual(c:getGenericParameter(1, false))",
    );
    assert_eq!(other.as_boolean(), Some(false), "two knobs, two parameters");
}

#[test]
fn the_named_cache_and_the_instance_cache_answer_the_same_methods() {
    // A page reaches the cache by name (`NI.DATA.ParameterCache`), or through the object
    // `StateCache:getParameterCache()` hands back. Those are two IMPL tables, and a method
    // on only one leaves the other route answering a stub proxy — which is how the MK1's
    // pages compared a proxy against a number and drew nothing.
    let host = host();
    let missing = text(
        &host,
        r#"local impl = __host.impl
           local named, inst = impl["NI.DATA.ParameterCache"], impl["ParameterCache"]
           local out = {}
           for _, key in ipairs({"getFocusPage", "getNumPages", "getGenericParameter", "getPageParameter", "isAutomated"}) do
               if named[key] == nil then out[#out + 1] = "named." .. key end
               if inst[key] == nil then out[#out + 1] = "instance." .. key end
           end
           return table.concat(out, ", ")"#,
    );
    assert_eq!(missing.as_deref(), Some(""), "every method answers on both caches");
}
