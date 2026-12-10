//! Where the phone is, for the account's other machines
//! ([`itsanas_node::places`]): whether to ask the system, what it said, and
//! whether another machine of the account asked where the phone is now
//! ([`itsanas_node::places::asks`]).

use jni::JNIEnv;
use jni::objects::JClass;
use jni::sys::{jboolean, jstring};

use crate::{answer, with_node};

/// A yes or no about the open node, `false` if none is open or it panics.
fn ask_node(
    question: impl Fn(&itsanas_node::Node, u64) -> bool + std::panic::RefUnwindSafe,
) -> jboolean {
    let yes = std::panic::catch_unwind(|| {
        with_node(|node| Ok(question(node, itsanas_discover::now_unix()))).unwrap_or(false)
    });
    u8::from(yes.unwrap_or(false))
}

/// Whether the phone is worth asking where it is: the choice is on here, and
/// the last position is old enough or another machine asked.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_placeDue(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    ask_node(itsanas_node::Node::place_due)
}

/// Whether another machine of the account asked where the phone is now and
/// the phone answers: a fresh reading, past the hour a known one is enough.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_placeAsked(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    ask_node(itsanas_node::Node::place_asked)
}

/// Whether the phone answers when asked: its position is given and the
/// person turned the answer on here. Its background job then hears the
/// account at every pass, whatever its pace.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_placeListens(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    ask_node(|node, _| listens(&node.config))
}

/// [`Java_fr_ngas_itsanas_Native_placeListens`], on a configuration.
pub(crate) fn listens(config: &itsanas_node::config::Config) -> bool {
    config.answer_locate && config.locate != itsanas_node::config::Locate::Off
}

/// The phone's system says it was at this point, `at` in unix seconds.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_placeRead(
    mut env: JNIEnv,
    _class: JClass,
    latitude: jni::sys::jdouble,
    longitude: jni::sys::jdouble,
    accuracy: jni::sys::jdouble,
    at: jni::sys::jlong,
) -> jstring {
    answer(&mut env, move || {
        let place = itsanas_node::places::Place::at(
            latitude,
            longitude,
            accuracy,
            u64::try_from(at).unwrap_or(0),
        );
        let told = with_node(|node| match place {
            Some(place) => Ok(node.place_read(place, itsanas_discover::now_unix())?),
            None => Ok(false),
        })?;
        Ok(told.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The background job hears every pass only for a phone that answers:
    /// the switch on and a position given. Sabotage: listen on the switch
    /// alone.
    #[test]
    fn the_phone_listens_for_an_ask_only_when_it_answers() {
        let mut config = itsanas_node::config::Config::default();
        assert!(!listens(&config));
        config.answer_locate = true;
        assert!(!listens(&config), "listening with its position off");
        config.locate = itsanas_node::config::Locate::Approximate;
        assert!(listens(&config));
        config.answer_locate = false;
        assert!(!listens(&config));
    }
}
