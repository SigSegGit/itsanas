//! Freeing the phone: which photos may leave its folders, each original read
//! again, and what the other machines prove of it.

use std::io::Read;

use itsanas_cli::phone::{self, offload_candidates, offload_done, offload_read};
use itsanas_cli::shell::Failure;
use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong, jstring};

use crate::{answer, text, with_node};

/// What is read of an original at a time.
const PIECE: i32 = 256 * 1024;

/// A `java.io.InputStream`, read from the thread that was handed it.
struct Stream<'a, 'env> {
    env: &'a mut JNIEnv<'env>,
    from: &'a JObject<'env>,
    piece: JByteArray<'env>,
}

impl Stream<'_, '_> {
    fn some(&mut self, into: &mut [u8]) -> jni::errors::Result<usize> {
        let most = jint::try_from(into.len()).unwrap_or(PIECE).min(PIECE);
        let arguments = [JValue::from(&self.piece), JValue::Int(0), JValue::Int(most)];
        let call = self
            .env
            .call_method(self.from, "read", "([BII)I", &arguments);
        let read = usize::try_from(call?.i()?).unwrap_or(0).min(into.len());
        // The bytes of a JVM are signed.
        let mut signed = vec![0_i8; read];
        self.env
            .get_byte_array_region(&self.piece, 0, &mut signed)?;
        for (to, from) in into.iter_mut().zip(signed) {
            *to = from.cast_unsigned();
        }
        Ok(read)
    }
}

impl Read for Stream<'_, '_> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.some(into).map_err(|error| {
            // The exception is this failure, said once: left pending, no other
            // call into the JVM is allowed.
            let _ = self.env.exception_clear();
            std::io::Error::other(format!("the photo could not be read: {error}"))
        })
    }
}

/// The photos this phone could free ([`offload_candidates`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_offloadCandidates(
    mut env: JNIEnv,
    _class: JClass,
    utc_offset: jlong,
    before: jlong,
) -> jstring {
    answer(&mut env, || {
        with_node(|node| offload_candidates(node, utc_offset, before))
    })
}

/// Read one original ([`offload_read`]). The stream stays the application's
/// to close.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_offloadRead<'env>(
    mut env: JNIEnv<'env>,
    _class: JClass<'env>,
    path: JString<'env>,
    stream: JObject<'env>,
) -> jstring {
    let path = text(&mut env, &path, "the path");
    let read = path.and_then(|path| {
        let piece = env
            .new_byte_array(PIECE)
            .map_err(|_| Failure::Usage("this phone has not enough memory".to_owned()))?;
        let original = Stream {
            env: &mut env,
            from: &stream,
            piece,
        };
        // Caught here and not in `answer`, which holds the same `env`.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_node(|node| offload_read(node, &path, original))
        }))
        .unwrap_or_else(|_| Err(Failure::Usage("the core panicked".to_owned())))
    });
    answer(&mut env, move || read)
}

/// What the other machines prove of the originals read ([`phone::offload_prove`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_offloadProve(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    answer(&mut env, || with_node(phone::offload_prove))
}

/// These left the phone's folders, a JSON list of account paths
/// ([`offload_done`]).
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_offloadDone(
    mut env: JNIEnv,
    _class: JClass,
    paths: JString,
) -> jstring {
    let paths = text(&mut env, &paths, "the photos");
    answer(&mut env, move || {
        let paths: Vec<String> = serde_json::from_str(&paths?)
            .map_err(|error| Failure::Usage(format!("not a list of photos: {error}")))?;
        with_node(|node| offload_done(node, &paths))
    })
}

/// This file of the account was just written back into the phone's folders, as
/// one row of a listing: the next walk does not take it for a new one.
#[unsafe(no_mangle)]
pub extern "system" fn Java_fr_ngas_itsanas_Native_folderHas(
    mut env: JNIEnv,
    _class: JClass,
    file: JString,
) -> jstring {
    let file = text(&mut env, &file, "the file");
    answer(&mut env, move || {
        let file = file?;
        with_node(|node| crate::folder::folder_has(node, &file))
    })
}
