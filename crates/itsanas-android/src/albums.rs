//! Albums of photos, and what is shared with another account.

use itsanas_cli::phone::{album, shared};
use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;

use crate::{answer, text, with_node};

/// What the person does to an album ([`album`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_album(
    mut env: JNIEnv,
    _class: JClass,
    asked: JString,
) -> jstring {
    let asked = text(&mut env, &asked, "the album");
    answer(&mut env, move || {
        let asked = asked?;
        with_node(|node| album(node, &asked))
    })
}

/// What the person does with a folder, an album or files shared between
/// accounts ([`shared`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_shared(
    mut env: JNIEnv,
    _class: JClass,
    asked: JString,
) -> jstring {
    let asked = text(&mut env, &asked, "the share");
    answer(&mut env, move || {
        let asked = asked?;
        with_node(|node| shared(node, &asked))
    })
}
