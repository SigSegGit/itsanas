//! Albums of photos.

use itsanas_cli::phone::album;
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
