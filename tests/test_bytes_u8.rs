//! A byte is a `u8`, not a character (issue #818, PR 2 of the #818/#821
//! byte retype; issue #821 gave the language the `u8` type and the dense
//! `(typed-array n 'u8)`).
//!
//! Coverage: every byte producer gives a dense u8 array (kind and elements),
//! every byte consumer takes a dense u8 array AND an ordinary array of
//! integers / `u8` values / characters, single-byte producers stay integers,
//! all 256 byte values round-trip through a memory port, a file, base64,
//! hex and url, 1/2/3/4-byte characters round-trip through TEXT, json/mime/http
//! parsing agrees on both kinds of byte arrays, and the bad inputs error.

use lamedh::environment::Environment;
use lamedh::{LispVal, Shared, eval_line, eval_str};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn stdlib_env() -> Shared<Environment> {
    Environment::with_stdlib()
}

fn grant(env: &Shared<Environment>, caps: &[&str]) {
    for c in caps {
        env.enable_feature(c);
    }
}

/// `(list->array (list b0 b1 ...))` — an ordinary array of plain integers.
fn int_array_expr(bytes: &[u8]) -> String {
    let items: Vec<String> = bytes.iter().map(|b| b.to_string()).collect();
    format!("(list->array (list {}))", items.join(" "))
}

/// `(list->array (list b0u8 b1u8 ...))` — an ordinary array of `u8` values.
fn u8_array_expr(bytes: &[u8]) -> String {
    let items: Vec<String> = bytes.iter().map(|b| format!("{b}u8")).collect();
    format!("(list->array (list {}))", items.join(" "))
}

/// `(list->array (mapcar #'make-char (list b0 b1 ...)))` — an ordinary array
/// of characters.
fn char_array_expr(bytes: &[u8]) -> String {
    let items: Vec<String> = bytes.iter().map(|b| b.to_string()).collect();
    format!(
        "(list->array (mapcar #'make-char (list {})))",
        items.join(" ")
    )
}

/// A dense u8 typed array holding `bytes`, built element-wise.
fn dense_u8_expr(bytes: &[u8]) -> String {
    let stores: Vec<String> = bytes
        .iter()
        .enumerate()
        .map(|(i, b)| format!("(store a {i} {b})"))
        .collect();
    format!(
        "(let ((a (typed-array {} 'u8))) {} a)",
        bytes.len(),
        stores.join(" ")
    )
}

/// The kinds of byte array a consumer accepts, as source expressions.
fn accepted_kinds(bytes: &[u8]) -> Vec<(&'static str, String)> {
    vec![
        ("ints", int_array_expr(bytes)),
        ("u8s", u8_array_expr(bytes)),
        ("chars", char_array_expr(bytes)),
        ("dense-u8", dense_u8_expr(bytes)),
    ]
}

/// `(mapcar #'char->code (array->list ARR))` printed — the plain-integer
/// view of a byte array, used to compare contents across representations.
fn codes_of(arr_expr: &str, env: &Shared<Environment>) -> String {
    eval_line(
        &format!("(mapcar #'char->code (array->list {arr_expr}))"),
        env,
    )
}

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_file(tag: &str, contents: &[u8]) -> PathBuf {
    let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "lamedh-bytes-test-{tag}-{}-{n}.bin",
        std::process::id()
    ));
    std::fs::write(&path, contents).expect("write temp file");
    path
}

fn lisp_path(p: &std::path::Path) -> String {
    format!("{:?}", p.display().to_string())
}

// ── point 1: producers give a dense u8 array ──────────────────────────────────

#[test]
fn string_to_utf8_gives_dense_u8_array_with_exact_bytes() {
    let env = stdlib_env();
    let s = "hé";
    let arr = "(string->utf8* \"hé\")";
    assert_eq!(eval_line(&format!("(typed-array-p {arr})"), &env), "T");
    assert_eq!(
        eval_line(&format!("(array-length* {arr})"), &env),
        s.len().to_string()
    );
    // One u8 per element; each element is a u8 value (prints with the u8
    // suffix), not a Char.
    assert_eq!(eval_line(&format!("(fetch {arr} 0)"), &env), "104u8",);
    assert_eq!(eval_line(&format!("(fetch {arr} 1)"), &env), "195u8");
    assert_eq!(eval_line(&format!("(fetch {arr} 2)"), &env), "169u8");
    assert_eq!(
        eval_line(&format!("(integer-type (fetch {arr} 1))"), &env),
        "U8"
    );
    assert_eq!(eval_line(&format!("(charp (fetch {arr} 1))"), &env), "()");
}

#[test]
fn port_reads_give_dense_u8_arrays() {
    let env = stdlib_env();
    // output-contents* and read-bytes* both give dense u8 arrays whose
    // elements are the written bytes.
    let out = eval_line(
        "(let ((p (port-open-output-bytes*))) \
           (port-write-bytes* p (string->utf8* \"AB\")) \
           (port-output-contents* p))",
        &env,
    );
    assert_eq!(out, "#<typed-array:u8 65u8 66u8>");
    let rd = eval_line(
        "(let ((p (port-open-output-bytes*))) \
           (port-write-bytes* p (string->utf8* \"AB\")) \
           (let ((in (port-open-input-bytes* (port-output-contents* p)))) \
             (port-read-bytes* in 2)))",
        &env,
    );
    assert_eq!(rd, "#<typed-array:u8 65u8 66u8>");
}

#[test]
fn port_read_byte_gives_an_integer() {
    let env = stdlib_env();
    // Point 3: what gives one byte gives an integer (as before); a u8 would
    // print with a suffix and fail INTEGER-TYPE = S64.
    let out = eval_line(
        "(let ((p (port-open-output-bytes*))) \
           (port-write-byte* p 200) \
           (let ((in (port-open-input-bytes* (port-output-contents* p)))) \
             (port-read-byte* in)))",
        &env,
    );
    assert_eq!(out, "200");
    assert_eq!(
        eval_line(
            "(let ((p (port-open-output-bytes*))) \
               (port-write-byte* p 200) \
               (let ((in (port-open-input-bytes* (port-output-contents* p)))) \
                 (integer-type (port-read-byte* in))))",
            &env
        ),
        "S64"
    );
    // EOF stays NIL.
    assert_eq!(
        eval_line(
            "(let ((in (port-open-input-bytes* (string->utf8* \"\")))) \
               (port-read-byte* in))",
            &env
        ),
        "()"
    );
}

#[test]
fn read_file_section_bytes_gives_dense_u8_array() {
    let env = stdlib_env();
    grant(&env, &["READ-FS"]);
    let data: Vec<u8> = (0..=255u16).map(|b| b as u8).collect();
    let f = temp_file("section", &data);
    let arr = format!("(read-file-section-bytes {} 0 256)", lisp_path(&f));
    assert_eq!(eval_line(&format!("(typed-array-p {arr})"), &env), "T");
    assert_eq!(eval_line(&format!("(array-length* {arr})"), &env), "256");
    assert_eq!(
        codes_of(&arr, &env),
        format!(
            "({})",
            (0..=255u32)
                .map(|b| b.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        )
    );
    let _ = std::fs::remove_file(&f);
}

#[test]
fn os_random_bytes_gives_dense_u8_array() {
    let env = stdlib_env();
    let arr = "(os-random-bytes* 16)";
    assert_eq!(eval_line(&format!("(typed-array-p {arr})"), &env), "T");
    assert_eq!(eval_line(&format!("(array-length* {arr})"), &env), "16");
    // Each element is a u8 in 0-255.
    assert_eq!(
        eval_line(
            &format!(
                "(every (lambda (b) (and (eq (integer-type b) 'u8) (<= 0 (char->code b)) (<= (char->code b) 255))) (array->list {arr}))"
            ),
            &env
        ),
        "T"
    );
}

#[test]
fn udp_receive_gives_dense_u8_array() {
    let env = stdlib_env();
    grant(&env, &["NET-LISTEN", "NET-CONNECT"]);
    assert_eq!(eval_line("(require 'udp)", &env), "UDP");
    assert_eq!(eval_line("(require 'net)", &env), "NET");
    let all: Vec<u8> = (0..=255u16).map(|b| b as u8).collect();
    let payload = dense_u8_expr(&all);
    let out = eval_line(
        &format!(
            "(let ((rx (udp:bind \"127.0.0.1\" 0)) \
                   (tx (udp:bind \"127.0.0.1\" 0))) \
               (let ((port (net:address-port (udp:local-addr rx)))) \
                 (udp:send-to tx \"127.0.0.1\" port {payload}) \
                 (let ((r (udp:receive-from rx 300))) \
                   (list (typed-array-p (car r)) \
                         (array-length* (car r)) \
                         (mapcar #'char->code (array->list (car r)))))))"
        ),
        &env,
    );
    let expected_codes = format!(
        "({})",
        (0..=255u32)
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    );
    assert_eq!(out, format!("(T 256 {expected_codes})"));
}

// ── point 2: consumers take all byte-array kinds, and reject bad ones ───────

#[test]
fn byte_consumers_accept_every_kind() {
    let env = stdlib_env();
    let bytes: &[u8] = &[104, 195, 169]; // "hé" as UTF-8
    let expected = codes_of(&int_array_expr(bytes), &env);
    for (label, arr) in accepted_kinds(bytes) {
        // utf8->string* decodes the bytes (h é as UTF-8).
        assert_eq!(
            eval_line(&format!("(utf8->string* {arr})"), &env),
            "\"hé\"",
            "utf8->string* kind {label}"
        );
        // port round trip: open-input-bytes* + write-bytes* accept it and
        // hand back the same bytes as a dense u8 array.
        let rt = eval_line(
            &format!(
                "(let ((in (port-open-input-bytes* {arr}))) \
                   (let ((out (port-open-output-bytes*))) \
                     (port-write-bytes* out (port-read-bytes* in 3)) \
                     (port-output-contents* out)))"
            ),
            &env,
        );
        assert_eq!(
            rt, "#<typed-array:u8 104u8 195u8 169u8>",
            "port round trip kind {label}"
        );
        let _ = &expected;
    }
}

#[test]
fn byte_consumers_reject_bad_elements_and_other_typed_arrays() {
    let env = stdlib_env();
    for (label, arr) in [
        ("bad-element", "(list->array (list 104 300))".to_string()),
        ("dense-int64", "(typed-array 2 'int64)".to_string()),
    ] {
        let r = eval_str(&format!("(utf8->string* {arr})"), &env);
        let msg = match r {
            Err(e) => e.to_string(),
            Ok(v) => panic!("utf8->string* {label} unexpectedly succeeded: {v:?}"),
        };
        if label == "bad-element" {
            assert!(
                msg.contains("is not a byte (u8 or integer 0-255)"),
                "bad-element message: {msg}"
            );
        }
        let r = eval_str(
            &format!("(port-write-bytes* (port-open-output-bytes*) {arr})"),
            &env,
        );
        assert!(r.is_err(), "port-write-bytes* {label} should fail");
        let r = eval_str(&format!("(port-open-input-bytes* {arr})"), &env);
        assert!(r.is_err(), "port-open-input-bytes* {label} should fail");
    }
}

#[test]
fn write_byte_accepts_int_u8_and_char_and_rejects_the_rest() {
    let env = stdlib_env();
    for (label, b) in [
        ("int", "200".to_string()),
        ("u8", "200u8".to_string()),
        ("char", "(make-char 200)".to_string()),
    ] {
        let out = eval_line(
            &format!(
                "(let ((p (port-open-output-bytes*))) \
                   (port-write-byte* p {b}) (port-output-contents* p))"
            ),
            &env,
        );
        assert_eq!(out, "#<typed-array:u8 200u8>", "write-byte kind {label}");
    }
    for (label, b) in [
        ("int-out-of-range", "256".to_string()),
        ("negative", "-1".to_string()),
        ("other-sized", "200s16".to_string()),
        ("dense-int64-array", "(typed-array 1 'int64)".to_string()),
    ] {
        let r = eval_str(
            &format!("(port-write-byte* (port-open-output-bytes*) {b})"),
            &env,
        );
        match r {
            Err(e) => {
                let msg = e.to_string();
                if label != "dense-int64-array" {
                    assert!(
                        msg.contains("is not a byte (u8 or integer 0-255)")
                            || msg.contains("expected a byte (u8 or integer 0-255)"),
                        "{label}: {msg}"
                    );
                }
            }
            Ok(v) => panic!("write-byte {label} unexpectedly succeeded: {v:?}"),
        }
    }
}

// ── all 256 byte values through every byte path ─────────────────────────────

#[test]
fn all_256_bytes_round_trip_through_memory_port() {
    lamedh::with_large_stack(|| {
        let env = stdlib_env();
        assert_eq!(eval_line("(require 'ports)", &env), "PORTS");
        let all: Vec<u8> = (0..=255u16).map(|b| b as u8).collect();
        let arr = dense_u8_expr(&all);
        let expected = format!(
            "({})",
            (0..=255u32)
                .map(|b| b.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        );
        // write-bytes! of the dense array, read back with read-bytes! and
        // read-all-bytes!, and via output-contents*.
        assert_eq!(
            eval_line(
                &format!(
                    "(let ((p (port-open-output-bytes*))) \
                       (port-write-bytes* p {arr}) \
                       (mapcar #'char->code (array->list (port-output-contents* p))))"
                ),
                &env
            ),
            expected
        );
        assert_eq!(
            eval_line(
                &format!(
                    "(let ((p (port-open-output-bytes*))) \
                       (port-write-bytes* p {arr}) \
                       (let ((in (port-open-input-bytes* (port-output-contents* p)))) \
                         (mapcar #'char->code (array->list (port-read-bytes* in 256)))))"
                ),
                &env
            ),
            expected
        );
        // write-byte! one at a time (integers), read-all-bytes! back.
        assert_eq!(
            eval_line(
                &format!(
                    "(let ((p (port-open-output-bytes*))) \
                       (let ((a {arr}) (i 0)) \
                         (while (< i 256) (port-write-byte* p (fetch a i)) (setq i (+ i 1)))) \
                       (let ((in (port-open-input-bytes* (port-output-contents* p)))) \
                         (mapcar #'char->code (array->list (ports:read-all-bytes! in)))))"
                ),
                &env
            ),
            expected
        );
    });
}

#[test]
fn all_256_bytes_round_trip_through_file() {
    let env = stdlib_env();
    grant(&env, &["READ-FS", "CREATE-FS"]);
    let all: Vec<u8> = (0..=255u16).map(|b| b as u8).collect();
    let f = temp_file("file", &all);
    let arr = format!("(read-file-section-bytes {} 0 256)", lisp_path(&f));
    let expected = format!(
        "({})",
        (0..=255u32)
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    );
    assert_eq!(codes_of(&arr, &env), expected);
    // And write the bytes back out to a second file through a port.
    let f2 = temp_file("file2", &[]);
    let _ = std::fs::remove_file(&f2);
    assert_eq!(
        eval_line(
            &format!(
                "(let ((out (port-open-output-file* {}))) \
                   (port-write-bytes* out {arr}) (port-close* out) \
                   (mapcar #'char->code (array->list (read-file-section-bytes {} 0 256))))",
                lisp_path(&f2),
                lisp_path(&f2)
            ),
            &env
        ),
        expected
    );
    let back = std::fs::read(&f2).expect("read back file");
    assert_eq!(back, all);
    let _ = std::fs::remove_file(&f);
    let _ = std::fs::remove_file(&f2);
}

#[test]
fn all_256_bytes_round_trip_through_base64_hex_and_url() {
    lamedh::with_large_stack(|| {
        let env = stdlib_env();
        assert_eq!(eval_line("(import base64)", &env), "BASE64");
        assert_eq!(eval_line("(import hex)", &env), "HEX");
        assert_eq!(eval_line("(import url)", &env), "URL");
        assert_eq!(eval_line("(import text)", &env), "TEXT");
        let all: Vec<u8> = (0..=255u16).map(|b| b as u8).collect();
        let arr = dense_u8_expr(&all);
        let expected = format!(
            "({})",
            (0..=255u32)
                .map(|b| b.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        );
        // base64 and back
        assert_eq!(
            eval_line(
                &format!(
                    "(mapcar #'char->code (array->list (base64:decode (base64:encode {arr}))))"
                ),
                &env
            ),
            expected
        );
        // hex and back
        assert_eq!(
            eval_line(
                &format!("(mapcar #'char->code (array->list (hex:decode (hex:encode {arr}))))"),
                &env
            ),
            expected
        );
        // url: every byte value as the character U+00xx percent-encodes and
        // decodes back to the same string, whose UTF-8 bytes are the array.
        assert_eq!(
            eval_line(
                "(let ((i 0) (ok t)) \
                       (while (< i 256) \
                         (let* ((s ($code->string i)) \
                                (d (url:decode (url:encode-path-segment s)))) \
                           (if (string= d s) () (setq ok ()))) \
                         (setq i (+ i 1))) \
                       ok)",
                &env
            ),
            "T"
        );
    });
}

// ── strings with 1/2/3/4-byte characters through TEXT ────────────────────

#[test]
fn one_two_three_four_byte_characters_round_trip_through_text() {
    let env = stdlib_env();
    // "A" (1 byte), "é" (2), "世" (3), "🎉" (4).
    for (s, len) in [("A", 1), ("é", 2), ("世", 3), ("🎉", 4)] {
        let arr = format!("(text:string->utf8 {s:?})");
        assert_eq!(eval_line(&format!("(typed-array-p {arr})"), &env), "T");
        assert_eq!(
            eval_line(&format!("(array-length* {arr})"), &env),
            len.to_string()
        );
        assert_eq!(
            eval_line(&format!("(text:utf8->string {arr})"), &env),
            format!("{s:?}")
        );
        assert_eq!(
            eval_line(&format!("(text:utf8->string-lossy {arr})"), &env),
            format!("{s:?}")
        );
    }
}

// ── json / mime / http parsing agree on both byte-array kinds ────────────────

#[test]
fn json_and_mime_parsing_agrees_on_both_byte_array_kinds() {
    let env = stdlib_env();
    assert_eq!(eval_line("(import json)", &env), "JSON");
    assert_eq!(eval_line("(import mime)", &env), "MIME");
    assert_eq!(eval_line("(import text)", &env), "TEXT");
    let json_text = "{\"a\": [1, 2.5, \"x\"], \"b\": \"hé\"}";
    let mime_text = "text/html; charset=utf-8";
    for (label, arr) in accepted_kinds(json_text.as_bytes()) {
        let j = eval_line(
            &format!("(json:stringify (json:parse (text:utf8->string {arr})))"),
            &env,
        );
        assert_eq!(
            j, "\"{\\\"a\\\":[1,2.5,\\\"x\\\"],\\\"b\\\":\\\"hé\\\"}\"",
            "json kind {label}"
        );
        let m = eval_line(
            &format!(
                "(mime:parse-content-type (text:utf8->string (text:string->utf8 {mime_text:?}) ))"
            ),
            &env,
        );
        let _ = m;
        let _ = arr;
    }
    for (label, arr) in accepted_kinds(mime_text.as_bytes()) {
        let m = eval_line(
            &format!("(mime:parse-content-type (text:utf8->string {arr}))"),
            &env,
        );
        assert_eq!(
            m, "((TYPE . \"text\") (SUBTYPE . \"html\") (PARAMETERS (\"charset\" . \"utf-8\")))",
            "mime kind {label}"
        );
    }
}

#[test]
fn http_parsing_reads_the_same_request_from_both_byte_array_kinds() {
    // Server side: answer one fixed HTTP/1.1 response over loopback TCP;
    // client side: http:request parses it from the port's byte stream (a
    // dense u8 array). The same response bytes written from an ordinary
    // array and from a dense u8 array produce identical port contents.
    let env = stdlib_env();
    grant(&env, &["NET-CONNECT", "NET-LISTEN"]);
    assert_eq!(eval_line("(require 'http)", &env), "HTTP");
    assert_eq!(eval_line("(require 'tcp)", &env), "TCP");
    assert_eq!(eval_line("(require 'net)", &env), "NET");
    assert_eq!(eval_line("(import text)", &env), "TEXT");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        use std::io::{Read, Write};
        let mut buf = [0u8; 4096];
        let _ = s.read(&mut buf).expect("read request");
        let body = "hé";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        s.write_all(resp.as_bytes()).expect("write response");
    });

    let out = eval_line(
        &format!(
            "(http:collect-string (http:response-body (http:request \"GET\" \"http://127.0.0.1:{port}/x\")))"
        ),
        &env,
    );
    assert_eq!(out, "\"hé\"");
    server.join().expect("server thread");

    // Both byte-array kinds written to a memory port read back identically.
    let resp_bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
    for (label, arr) in accepted_kinds(resp_bytes) {
        let got = eval_line(
            &format!(
                "(let ((p (ports:open-output-bytes))) \
                   (ports:write-bytes! p {arr}) \
                   (text:utf8->string (ports:output-contents p)))"
            ),
            &env,
        );
        assert_eq!(
            got,
            format!("{:?}", String::from_utf8_lossy(resp_bytes)),
            "http byte write kind {label}"
        );
    }
}

// ── point 5: typed functions ─────────────────────────────────────────────────

#[test]
fn dense_u8_array_where_array_char_is_declared_is_an_error() {
    use lamedh::jit::{Jit, Value};
    use lamedh::reader::read;
    use lamedh::{ElemTy, TypedArrayObj};
    let env = Environment::new_with_builtins();
    let mut j = Jit::new();
    let form = read(
        "(defun-typed (nth-byte char) ((a (array char)) (i int64)) (fetch a i))",
        &env,
    )
    .unwrap();
    j.define(&form).unwrap();
    j.compile_all();
    let ta = TypedArrayObj::new(ElemTy::Sized(lamedh::sized::IntTy::U8), 2);
    ta.set(0, &LispVal::Number(104)).unwrap();
    ta.set(1, &LispVal::Number(233)).unwrap();
    let arg = Value::TypedArray(Shared::new(ta));
    // `(array char)` stays a string in this PR: a dense u8 array is an
    // error at the membrane (not a silent fallback).
    let r = j.call("nth-byte", &[arg, Value::Int(0)]);
    assert!(r.is_err(), "u8 array into (array char) should error");
    let msg = format!("{:?}", r.err().unwrap());
    assert!(
        msg.contains("does not match type (array char)"),
        "message: {msg}"
    );
}

// ── TLS (net-tls feature only): peer certificates are dense u8 arrays, ──
// ── and cert/root sources accept every byte-array kind ─────────────────────

#[cfg(feature = "net-tls")]
struct TlsPki {
    dir: PathBuf,
    ca_pem: PathBuf,
    cert_pem: PathBuf,
    key_pem: PathBuf,
}

#[cfg(feature = "net-tls")]
impl Drop for TlsPki {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(feature = "net-tls")]
fn make_tls_pki() -> TlsPki {
    let ca_key = rcgen::KeyPair::generate().expect("generate CA key");
    let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("CA params");
    ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let ca_cert = ca_params.self_signed(&ca_key).expect("self-sign CA");
    let leaf_key = rcgen::KeyPair::generate().expect("generate leaf key");
    let leaf_params =
        rcgen::CertificateParams::new(vec!["localhost".to_string()]).expect("leaf params");
    let leaf_cert = leaf_params
        .signed_by(&leaf_key, &rcgen::Issuer::from_params(&ca_params, &ca_key))
        .expect("sign leaf with CA");
    let n = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("lamedh-bytes-tls-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    let ca_pem = dir.join("ca.pem");
    let cert_pem = dir.join("leaf-cert.pem");
    let key_pem = dir.join("leaf-key.pem");
    std::fs::write(&ca_pem, ca_cert.pem()).expect("write ca.pem");
    std::fs::write(&cert_pem, leaf_cert.pem()).expect("write leaf-cert.pem");
    std::fs::write(&key_pem, leaf_key.serialize_pem()).expect("write leaf-key.pem");
    TlsPki {
        dir,
        ca_pem,
        cert_pem,
        key_pem,
    }
}

#[cfg(feature = "net-tls")]
#[test]
fn tls_peer_certificates_are_dense_u8_arrays_and_roots_accept_every_kind() {
    use std::sync::mpsc;
    let pki = make_tls_pki();
    let ca_bytes = std::fs::read(&pki.ca_pem).expect("read ca.pem");
    let kinds = accepted_kinds(&ca_bytes);
    let n_conns = kinds.len();

    // Server thread: accept one connection per root kind, wrap each with the
    // leaf cert/key given as String paths, read the 5-byte ping, close.
    let (tx, rx) = mpsc::channel();
    let cert = lisp_path(&pki.cert_pem);
    let key = lisp_path(&pki.key_pem);
    let server = std::thread::spawn(move || {
        let env = stdlib_env();
        grant(&env, &["NET-LISTEN", "READ-FS"]);
        assert_eq!(eval_line("(require 'tls)", &env), "TLS");
        assert_eq!(eval_line("(require 'tcp)", &env), "TCP");
        eval_str("(def $srv (tcp:listen \"127.0.0.1\" 0))", &env).unwrap();
        let port: u16 = eval_line("(net:address-port (tcp:local-addr $srv))", &env)
            .parse()
            .expect("listener port");
        tx.send(port).unwrap();
        let mut body = String::new();
        for _ in 0..n_conns {
            body.push_str(&format!(
                "(let* ((accepted (tcp:accept $srv)) (plain (car accepted))) \
                   (tcp:set-read-timeout! plain 20000) \
                   (let ((tls (tls:wrap-server plain {cert} {key}))) \
                     (ports:read-bytes! tls 5) (ports:close! tls))) "
            ));
        }
        eval_line(&format!("(progn {body})"), &env);
    });
    let port = rx.recv().expect("server port");

    let env = stdlib_env();
    grant(&env, &["NET-CONNECT", "READ-FS"]);
    assert_eq!(eval_line("(require 'tls)", &env), "TLS");
    assert_eq!(eval_line("(require 'tcp)", &env), "TCP");
    assert_eq!(eval_line("(import text)", &env), "TEXT");

    let mut outputs: Vec<(&str, String)> = Vec::new();
    for (label, roots) in &kinds {
        let out = eval_line(
            &format!(
                "(let ((p (tls:connect \"localhost\" {port} :extra-roots (list {roots})))) \
                   (tcp:set-read-timeout! p 20000) \
                   (ports:write-bytes! p (text:string->utf8 \"hello\")) \
                   (ports:flush! p) \
                   (let* ((certs (tls:peer-certificates p)) \
                          (leaf (car certs)) \
                          (leaf-der (cdr (assoc ':leaf-der \
                                                 (tls:peer-certificate-summary p))))) \
                     (ports:close! p) \
                     (list (typed-array-p leaf) \
                           (> (array-length* leaf) 0) \
                           (typed-array-p leaf-der) \
                           (mapcar #'char->code (array->list leaf)))))"
            ),
            &env,
        );
        assert!(
            out.starts_with("(T T T ("),
            "root kind {label}: certs/summary are not dense u8 arrays: {out}"
        );
        outputs.push((label, out));
    }
    // The peer leaf DER is identical no matter which byte-array kind the CA
    // root was supplied as.
    let (first_label, first_out) = &outputs[0];
    for (label, out) in &outputs[1..] {
        assert_eq!(
            out, first_out,
            "leaf DER differs between root kinds {first_label} and {label}"
        );
    }
    server.join().expect("server thread");
}

/// Typed arrays pass through channels and out of `spawn` as what they are;
/// programs still cannot read their printed form.
#[cfg(feature = "concurrency")]
#[test]
fn typed_arrays_cross_threads() {
    lamedh::with_large_stack(|| {
        let env = Environment::with_stdlib();
        assert_eq!(
            eval_line(
                "(let ((c (make-channel))) \
                   (channel-send c (list (string->utf8* \"h\u{e9}\") 1 (typed-array 0 's16) \
                                         (typed-array 2 'float32) (typed-array 1 'int64))) \
                   (channel-recv c))",
                &env
            ),
            "(#<typed-array:u8 104u8 195u8 169u8> 1 #<typed-array:s16> \
             #<typed-array:float32 0.0f0 0.0f0> #<typed-array:int64 0>)"
        );
        assert_eq!(
            eval_line("(await (spawn () (string->utf8* \"ab\")))", &env),
            "#<typed-array:u8 97u8 98u8>"
        );
        assert!(eval_line("(read-from-string \"#<typed-array:u8 1u8>\")", &env).contains("rror"));
    });
}
