//! ITSaNAS in the file picker of the other applications (`Documents.kt`), and
//! the folders a person makes.

use itsanas_cli::phone::{
    file_at, free_path, new_folder, read_close, read_open, read_opened, trash_put_from_outside,
};
use itsanas_cli::shell::Failure;
use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring};

use crate::photos::bytes;
use crate::{answer, text, with_node};

/// Make a folder, empty until a file is in it ([`new_folder`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_newFolder(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    let path = text(&mut env, &path, "the folder");
    answer(&mut env, move || {
        let path = path?;
        with_node(|node| new_folder(node, &path))
    })
}

/// Where something new called `name` goes in a folder ([`free_path`]): the path alone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_freePath(
    mut env: JNIEnv,
    _class: JClass,
    folder: JString,
    name: JString,
) -> jstring {
    let folder = text(&mut env, &folder, "the folder");
    let name = text(&mut env, &name, "the name");
    answer(&mut env, move || {
        let (folder, name) = (folder?, name?);
        with_node(|node| free_path(node, &folder, &name))
    })
}

/// One file as its folder lists it ([`file_at`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_fileAt(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    let path = text(&mut env, &path, "the path");
    answer(&mut env, move || {
        let path = path?;
        with_node(|node| file_at(node, &path))
    })
}

/// Open a file that is on this phone, to be read by its number ([`read_open`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_readOpen(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jstring {
    let path = text(&mut env, &path, "the path");
    answer(&mut env, move || {
        let path = path?;
        with_node(|node| read_open(node, &path))
    })
}

/// A part of a file opened ([`read_opened`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_readOpened(
    mut env: JNIEnv,
    _class: JClass,
    id: jlong,
    offset: jlong,
    most: jint,
) -> jbyteArray {
    bytes(&mut env, move || {
        let (Ok(id), Ok(offset), Ok(most)) = (
            u64::try_from(id),
            u64::try_from(offset),
            usize::try_from(most),
        ) else {
            return Err(Failure::Usage("no such part of a file".to_owned()));
        };
        with_node(|node| read_opened(node, id, offset, most)).map(Some)
    })
}

/// A file opened is read no more ([`read_close`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_readClose(
    _env: JNIEnv,
    _class: JClass,
    id: jlong,
) {
    if let Ok(id) = u64::try_from(id) {
        read_close(id);
    }
}

/// A delete another application asks for ([`trash_put_from_outside`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_trashPutFromOutside(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
    folder: jboolean,
) -> jstring {
    let path = text(&mut env, &path, "the path");
    answer(&mut env, move || {
        let path = path?;
        with_node(|node| trash_put_from_outside(node, &path, folder != 0))
    })
}
