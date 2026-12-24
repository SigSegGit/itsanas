//! Photos that look alike: the looks the application takes, and the groups.

use itsanas_cli::phone::{alike, alike_keep, alike_looked};
use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::{jlong, jstring};

use crate::{answer, text, with_node};

/// The groups, and the photos yet to be looked at ([`alike`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_alike(
    mut env: JNIEnv,
    _class: JClass,
    utc_offset: jlong,
) -> jstring {
    answer(&mut env, || with_node(|node| alike(node, utc_offset)))
}

/// Looks just taken ([`alike_looked`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_alikeLooked(
    mut env: JNIEnv,
    _class: JClass,
    looks: JString,
) -> jstring {
    let looks = text(&mut env, &looks, "the looks");
    answer(&mut env, move || {
        let looks = looks?;
        with_node(|node| alike_looked(node, &looks))
    })
}

/// A group the person keeps whole ([`alike_keep`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_alikeKeep(
    mut env: JNIEnv,
    _class: JClass,
    keys: JString,
) -> jstring {
    let keys = text(&mut env, &keys, "the photos");
    answer(&mut env, move || {
        let keys = keys?;
        with_node(|node| alike_keep(node, &keys))
    })
}
