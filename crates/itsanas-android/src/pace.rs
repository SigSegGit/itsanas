//! What the sync policy says to do right now, and at what pace: the phone's
//! conditions, and the pace chosen for this machine on the Settings slider,
//! read from the control file of its node's home.

use std::path::Path;

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jboolean;
use jni::sys::jstring;

use crate::{answer, home_of};

/// The conditions a phone reports, as the policy reads them.
// Five independent readings of the phone, as Kotlin passes them.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub metered: bool,
    pub charging: bool,
    pub battery_low: bool,
    pub foreground: bool,
    pub content_on_metered: bool,
}

/// The policy's plan for a phone whose node lives at `home`: background on,
/// and the pace chosen there ([`itsanas_cli::phone::chosen_pace`]; "live" only
/// in application mode).
pub(crate) fn plan_at(home: &Path, seen: Seen) -> itsanas_policy::Plan {
    let conditions = itsanas_policy::Conditions {
        network: if seen.metered {
            itsanas_policy::Network::Metered
        } else {
            itsanas_policy::Network::Unmetered
        },
        power: if seen.battery_low {
            itsanas_policy::Power::Low
        } else if seen.charging {
            itsanas_policy::Power::Charging
        } else {
            itsanas_policy::Power::OnBattery
        },
        attention: if seen.foreground {
            itsanas_policy::Attention::Foreground
        } else {
            itsanas_policy::Attention::Background
        },
    };
    let settings = itsanas_policy::Settings {
        content_on_metered: seen.content_on_metered,
        background: true,
        every: itsanas_cli::phone::chosen_pace(home),
        ..itsanas_policy::Settings::default()
    };
    itsanas_policy::plan(conditions, settings)
}

/// [`plan_at`] in the JSON Kotlin reads.
pub(crate) fn plan_json(plan: itsanas_policy::Plan) -> String {
    serde_json::json!({
        "scope": match plan.scope {
            itsanas_policy::Scope::Nothing => "nothing",
            itsanas_policy::Scope::Metadata => "metadata",
            itsanas_policy::Scope::Everything => "everything",
        },
        "everySeconds": plan.every.map(|every| every.as_secs()),
        "because": plan.because,
        // The phone's own bounds, so that no number is written twice.
        "hostEverySeconds": itsanas_policy::HOSTING_ON_BATTERY.as_secs(),
        "silentAfterSeconds": itsanas_policy::SILENT_AFTER.as_secs(),
    })
    .to_string()
}

/// What the sync policy says to do right now, and why.
///
/// The shell reports the conditions it can see — Android answers "is this
/// connection metered" directly — and gets back an interval, a scope and a
/// sentence to show. Deciding this in Kotlin would mean a second copy of a
/// decision table that a desktop daemon has already been exercising.
// The JVM's two, the home and the five conditions the policy reads.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_plan(
    mut env: JNIEnv,
    _class: JClass,
    home: JString,
    metered: jboolean,
    charging: jboolean,
    battery_low: jboolean,
    foreground: jboolean,
    content_on_metered: jboolean,
) -> jstring {
    let home = home_of(&mut env, &home);
    answer(&mut env, move || {
        let seen = Seen {
            metered: metered != 0,
            charging: charging != 0,
            battery_low: battery_low != 0,
            foreground: foreground != 0,
            content_on_metered: content_on_metered != 0,
        };
        Ok(plan_json(plan_at(&home?, seen)))
    })
}
