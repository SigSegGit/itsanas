//! The Photos screen and the search: the account's photos, the content of one
//! that is on the phone, and the small pictures kept of them.

use itsanas_cli::phone::{
    bring_here, find, find_over, photos, private_choose, private_look, private_search, read_part,
    thumbs,
};
use itsanas_cli::shell::Failure;
use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring};

use crate::{answer, caught, text, throw, with_node};

/// [`answer`] for bytes; `None` is Kotlin's null.
pub(crate) fn bytes(
    env: &mut JNIEnv,
    body: impl FnOnce() -> Result<Option<Vec<u8>>, Failure>,
) -> jbyteArray {
    let Some(Some(bytes)) = caught(env, body) else {
        return std::ptr::null_mut();
    };
    if let Ok(array) = env.byte_array_from_slice(&bytes) {
        array.into_raw()
    } else {
        // A photo larger than what the application has left: it says so.
        let _ = env.exception_clear();
        throw(env, "this phone has not enough memory for that");
        std::ptr::null_mut()
    }
}

/// Every photo and film of the account ([`photos`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_photos(
    mut env: JNIEnv,
    _class: JClass,
    utc_offset: jlong,
) -> jstring {
    answer(&mut env, || with_node(|node| photos(node, utc_offset)))
}

/// The files that every one of some words names ([`find`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_find(
    mut env: JNIEnv,
    _class: JClass,
    asked: JString,
    again: jboolean,
) -> jstring {
    let asked = text(&mut env, &asked, "the words");
    answer(&mut env, move || {
        let asked = asked?;
        with_node(|node| find(node, &asked, again != 0))
    })
}

/// The hidden private folders a password typed in a search opens ([`private_look`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_privateLook(
    mut env: JNIEnv,
    _class: JClass,
    typed: JString,
) -> jstring {
    let typed = text(&mut env, &typed, "the words");
    answer(&mut env, move || {
        let typed = typed?;
        with_node(|node| private_look(node, &typed))
    })
}

/// What the search is for, files again when `files` ([`private_search`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_privateSearch(
    mut env: JNIEnv,
    _class: JClass,
    files: jboolean,
) -> jstring {
    answer(&mut env, move || {
        with_node(|node| private_search(&node.home, files != 0))
    })
}

/// Files for the page of the private folders to move in ([`private_choose`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_privateChoose(
    mut env: JNIEnv,
    _class: JClass,
    paths: JString,
) -> jstring {
    let paths = text(&mut env, &paths, "the files");
    answer(&mut env, move || private_choose(&paths?))
}

/// The search is over ([`find_over`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_findOver(_env: JNIEnv, _class: JClass) {
    find_over();
}

/// Have a file on this phone, fetched when it is not ([`bring_here`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_bringHere(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    let path = text(&mut env, &path, "the path");
    answer(&mut env, move || {
        let path = path?;
        with_node(|node| bring_here(node, &path))
    })
}

/// A part of a file that is on this phone ([`read_part`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_readPart(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
    offset: jlong,
    most: jint,
) -> jbyteArray {
    let path = text(&mut env, &path, "the path");
    bytes(&mut env, move || {
        let path = path?;
        let (Ok(offset), Ok(most)) = (u64::try_from(offset), usize::try_from(most)) else {
            return Err(Failure::Usage("no such part of a file".to_owned()));
        };
        with_node(|node| read_part(node, &path, offset, most)).map(Some)
    })
}

/// The thumbnail of that name, or null when it is to be made.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_thumb(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
) -> jbyteArray {
    let key = text(&mut env, &key, "the thumbnail's name");
    bytes(&mut env, move || {
        let key = key?;
        with_node(|node| thumbs::get(node, &key))
    })
}

/// Keep a thumbnail the application made.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_keepThumb(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
    picture: JByteArray,
) -> jstring {
    let key = text(&mut env, &key, "the thumbnail's name");
    let picture = env
        .convert_byte_array(&picture)
        .map_err(|_| Failure::Usage("the thumbnail was not bytes".to_owned()));
    answer(&mut env, move || {
        let (key, picture) = (key?, picture?);
        with_node(|node| thumbs::put(node, &key, &picture))?;
        Ok("{}".to_owned())
    })
}
