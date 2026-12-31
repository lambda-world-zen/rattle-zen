// The Remote protocol against encode.py's bytes, then every refusal.
use gaucho_remote::*;
use std::io::{self, Read};

struct Chunks<'a>(&'a [u8], usize);
impl Read for Chunks<'_> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let n = dst.len().min(self.1);
        self.0.read(&mut dst[..n])
    }
}

const ID: CallId = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

fn b(t: Ty) -> Box<Ty> { Box::new(t) }
fn bv(v: Value) -> Box<Value> { Box::new(v) }

fn main() {
    let stream = std::fs::read("stream.bin").unwrap();
    let sizes: Vec<usize> = std::fs::read_to_string("sizes.txt").unwrap()
        .split_whitespace().map(|s| s.parse().unwrap()).collect();
    let l = Limits::default();
    let root = digest(b"root");
    let sig = digest(b"sig");
    let mut objs = vec![b"inc x = x + 1".to_vec(), b"dependency".to_vec()];
    objs.sort_by_key(|o| digest(o));
    let hashes: Vec<Hash> = objs.iter().map(|o| digest(o)).collect();
    let call_nat = Call { id: ID, root, signature: sig, remaining_ms: 1000, grants: vec![], ty: Ty::Nat, input: Value::Nat(40) };
    let pair_ty = Ty::Pair(b(Ty::Nat), b(Ty::List(b(Ty::Text))));
    let call_pair = Call {
        id: ID, root, signature: sig, remaining_ms: 30000,
        grants: vec![Grant { kind: 1, object: digest(b"obj"), max_bytes: 4096, ms: 10000 }],
        ty: pair_ty.clone(),
        input: Value::Pair(bv(Value::Nat(40)), bv(Value::List(vec![Value::Text("a".into()), Value::Text("é".into())]))),
    };
    let need = Need { id: ID, hashes: hashes.clone() };
    let objects = Objects { id: ID, objects: hashes.iter().cloned().zip(objs.iter().cloned()).collect() };
    let messages = vec![
        Message::Hello { max_frame: 1 << 20 },
        Message::Call(call_nat.clone()),
        Message::Call(call_pair.clone()),
        Message::Reply(Reply { id: ID, outcome: Outcome::Ok(Ty::Option(b(Ty::Nat)), Value::Option(Some(bv(Value::Nat(42))))) }),
        Message::Reply(Reply { id: ID, outcome: Outcome::Failed(7, "no such definition".into()) }),
        Message::Reply(Reply { id: ID, outcome: Outcome::Cancelled }),
        Message::Reply(Reply { id: ID, outcome: Outcome::Unknown }),
        Message::Need(need.clone()),
        Message::Objects(objects.clone()),
        Message::Reserve,
        Message::Reserved(Some(ID)),
        Message::Reserved(None),
        Message::Cancel(ID),
    ];

    // 1. Exact bytes, both directions.
    let frames: Vec<Vec<u8>> = messages.iter().map(|m| m.encode(&l).unwrap()).collect();
    assert_eq!(frames.concat(), stream, "bytes differ from the independent encoder");
    assert_eq!(frames.iter().map(|f| f.len()).collect::<Vec<_>>(), sizes);
    let mut chunked = 0;
    for chunk in 1..=stream.len() {
        let mut r = Chunks(&stream, chunk);
        for m in &messages { assert_eq!(&Message::read(&mut r, &l).unwrap(), m); }
        assert!(r.0.is_empty());
        chunked += 1;
    }

    // 2. What the good frames answer.
    let nat_sig = Signature { root, signature: sig, input: Ty::Nat, output: Ty::Option(b(Ty::Nat)) };
    let pair_sig = Signature { input: pair_ty.clone(), ..nat_sig.clone() };
    call_nat.check(&nat_sig, &l).unwrap();
    call_pair.check(&pair_sig, &l).unwrap();
    if let Message::Reply(r) = &messages[3] { r.check(&ID, &nat_sig).unwrap(); }
    need.check(&ID, &hashes).unwrap();
    objects.check(&need).unwrap();

    let mut refused = 0;
    let mut expect = |got: Result<Message, Refusal>, want: &dyn Fn(&Refusal) -> bool, what: &str| {
        match got {
            Err(e) if want(&e) => refused += 1,
            other => panic!("{what}: expected a refusal, got {other:?}"),
        }
    };
    let dec = |f: &[u8]| Message::read(&mut &f[..], &l);
    let trunc = |e: &Refusal| *e == Refusal::Truncated;

    // 3. Every truncation of every frame.
    for f in &frames {
        for n in 0..f.len() { expect(dec(&f[..n]), &trunc, "truncated frame"); }
    }
    // 4. Header: magic, versions, kind, trailing bytes, lengths before allocating.
    for f in &frames {
        for i in 4..8 {
            let mut x = f.clone(); x[i] ^= 0x20;
            expect(dec(&x), &|e| matches!(e, Refusal::Malformed("not a Gaucho Remote frame")), "magic");
        }
        for i in 8..11 {
            for v in [0u8, 2, 255] {
                if v == f[i] { continue; }
                let mut x = f.clone(); x[i] = v;
                expect(dec(&x), &|e| matches!(e, Refusal::Version(_)), "version");
            }
        }
        for k in [8u8, 9, 255] {
            let mut x = f.clone(); x[11] = k;
            expect(dec(&x), &|e| matches!(e, Refusal::Malformed("unknown message kind")), "kind");
        }
        let mut x = f.clone();
        let n = u32::from_be_bytes(x[..4].try_into().unwrap()) + 1;
        x[..4].copy_from_slice(&n.to_be_bytes()); x.push(0);
        expect(dec(&x), &|e| matches!(e, Refusal::Malformed("trailing bytes")), "trailing");
    }
    for n in [0u32, 7, l.frame + 1, u32::MAX] {
        let mut x = frames[1].clone();
        x[..4].copy_from_slice(&n.to_be_bytes());
        let mut r = &x[..];
        expect(Message::read(&mut r, &l), &|e| *e == Refusal::Length(n), "length");
        assert_eq!(r.len(), x.len() - 4, "length refused after reading only the prefix");
    }

    // 5. Payloads: bad tags, text, depth, counts, grants, needs, objects.
    let with = |m: &Message, patch: &dyn Fn(&mut Vec<u8>)| { let mut f = m.encode(&l).unwrap(); patch(&mut f); f };
    let bool_call = Message::Call(Call { ty: Ty::Bool, input: Value::Bool(true), ..call_nat.clone() });
    expect(dec(&with(&bool_call, &|f| *f.last_mut().unwrap() = 2)), &|e| matches!(e, Refusal::Malformed("bool is not 0 or 1")), "bool");
    let opt_call = Message::Call(Call { ty: Ty::Option(b(Ty::Unit)), input: Value::Option(None), ..call_nat.clone() });
    expect(dec(&with(&opt_call, &|f| *f.last_mut().unwrap() = 2)), &|e| matches!(e, Refusal::Malformed("option tag is not 0 or 1")), "option");
    let pair_frame = &frames[2];
    let e_at = pair_frame.len() - 2; // "é" is the last two bytes
    expect(dec(&with(&messages[2], &|f| { f[e_at] = 0xff; f[e_at + 1] = 0xfe; })), &|e| matches!(e, Refusal::Malformed("text is not UTF-8")), "utf-8");
    let ty_at = pair_frame.len() - (1 + 3 + 8 + 4 + 5 + 6); // first type tag after the grant
    expect(dec(&with(&messages[2], &|f| f[ty_at] = 7)), &|e| matches!(e, Refusal::Malformed("unknown type")), "type tag");
    let mut deep = Ty::Nat;
    for _ in 0..l.depth { deep = Ty::Option(b(deep)); }
    let mut deep_frame = frames[1].clone();
    let at = deep_frame.len() - 9;
    let mut tags = vec![5u8; l.depth]; tags.push(2);
    deep_frame.splice(at..at + 1, tags.iter().cloned());
    deep_frame.truncate(deep_frame.len() - 8); deep_frame.extend_from_slice(&[0]);
    let n = (deep_frame.len() - 4) as u32; deep_frame[..4].copy_from_slice(&n.to_be_bytes());
    expect(dec(&deep_frame), &|e| matches!(e, Refusal::Limit("type depth")), "depth");
    assert!(Message::Call(Call { ty: deep.clone(), input: Value::Nat(1), ..call_nat.clone() }).encode(&l).is_err());
    let units = Message::Call(Call { ty: Ty::List(b(Ty::Unit)), input: Value::List(vec![]), ..call_nat.clone() });
    expect(dec(&with(&units, &|f| { let n = f.len(); f[n - 4..].copy_from_slice(&(l.items as u32 + 1).to_be_bytes()); })),
           &|e| matches!(e, Refusal::Limit("value items")), "list of units over the item bound");
    let nats = Message::Call(Call { ty: Ty::List(b(Ty::Nat)), input: Value::List(vec![]), ..call_nat.clone() });
    expect(dec(&with(&nats, &|f| { let n = f.len(); f[n - 4..].copy_from_slice(&1000u32.to_be_bytes()); })),
           &trunc, "list count larger than its bytes");
    let many = Message::Call(Call { grants: vec![call_pair.grants[0].clone(); l.grants + 1], ..call_nat.clone() });
    assert_eq!(many.encode(&l), Err(Refusal::Limit("grants")));
    expect(dec(&with(&messages[2], &|f| f[4 + 8 + 16 + 64 + 8] = l.grants as u8 + 1)), &|e| matches!(e, Refusal::Limit("grants")), "grant count");
    expect(dec(&with(&messages[2], &|f| f[4 + 8 + 16 + 64 + 9] = 2)), &|e| matches!(e, Refusal::Malformed("unknown grant kind")), "grant kind");
    let empty_need = with(&messages[7], &|f| { f.truncate(4 + 8 + 16); f.extend_from_slice(&[0, 0]); let n = (f.len() - 4) as u32; f[..4].copy_from_slice(&n.to_be_bytes()); });
    expect(dec(&empty_need), &|e| matches!(e, Refusal::Malformed("empty need")), "empty need");
    for bad in [vec![hashes[1], hashes[0]], vec![hashes[0], hashes[0]]] {
        let m = Message::Need(Need { id: ID, hashes: bad });
        assert!(m.encode(&l).is_err());
        let f = with(&messages[7], &|f| { let s = f.len() - 64; f[s..].copy_from_slice(&[if let Message::Need(n) = &m { [n.hashes[0], n.hashes[1]].concat() } else { vec![] }].concat()); });
        expect(dec(&f), &|e| matches!(e, Refusal::Malformed("need not strictly ascending")), "need order");
    }
    let tight = Limits { objects: 1, object_bytes: 12, ..l };
    expect(Message::read(&mut &frames[7][..], &tight), &|e| matches!(e, Refusal::Limit("objects")), "need count");
    expect(Message::read(&mut &frames[8][..], &tight), &|e| matches!(e, Refusal::Limit("objects")), "object count");
    expect(Message::read(&mut &frames[8][..], &Limits { object_bytes: 12, ..l }), &|e| matches!(e, Refusal::Limit("object bytes")), "object bytes");
    let last = frames[8].len() - 1;
    expect(dec(&with(&messages[8], &|f| f[last] ^= 1)), &|e| *e == Refusal::Digest(hashes[1]), "altered object");
    let swapped = Message::Objects(Objects { id: ID, objects: objects.objects.iter().rev().cloned().collect() });
    assert!(swapped.encode(&l).is_err());

    // 6. Frames that decode but do not answer what was asked.
    let mut mism = 0;
    let mut no = |r: Result<(), Refusal>, what: &str| { assert!(matches!(r, Err(Refusal::Mismatch(_)) | Err(Refusal::Limit(_))), "{what}: {r:?}"); mism += 1; };
    no(Call { root: sig, ..call_nat.clone() }.check(&nat_sig, &l), "other root");
    no(Call { signature: root, ..call_nat.clone() }.check(&nat_sig, &l), "other signature");
    no(Call { ty: Ty::Text, input: Value::Text("40".into()), ..call_nat.clone() }.check(&nat_sig, &l), "Text input to a Nat function");
    no(call_pair.check(&nat_sig, &l), "pair input to a Nat function");
    no(Call { remaining_ms: 0, ..call_nat.clone() }.check(&nat_sig, &l), "expired");
    no(Call { remaining_ms: l.max_ms + 1, ..call_nat.clone() }.check(&nat_sig, &l), "deadline over bound");
    let ok = Reply { id: ID, outcome: Outcome::Ok(Ty::Nat, Value::Nat(42)) };
    no(ok.check(&ID, &nat_sig), "result type");
    no(Reply { id: [9; 16], outcome: Outcome::Cancelled }.check(&ID, &nat_sig), "reply to another call");
    no(need.check(&ID, &hashes[..1]), "need outside the approved graph");
    no(need.check(&[9; 16], &hashes), "need for another call");
    no(Objects { id: ID, objects: objects.objects[..1].to_vec() }.check(&need), "missing object");
    no(Objects { id: [9; 16], ..objects.clone() }.check(&need), "objects for another call");
    assert_eq!(Message::Reply(Reply { id: ID, outcome: Outcome::Ok(Ty::Nat, Value::Bool(true)) }).encode(&l),
               Err(Refusal::Mismatch("value does not have its type")));

    println!("{} frames byte-exact against the independent encoder, read whole in {chunked} chunk sizes", frames.len());
    println!("{refused} malformed frames refused, {mism} well-formed frames that answer the wrong call refused");
}
