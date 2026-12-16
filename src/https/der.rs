//! The little DER kwant needs for its own certificate, without an X.509 crate: the leaf's
//! `notAfter` and serial (to know when to renew and to log which certificate is served), and a
//! PKCS#10 request for one DNS name signed with a P-256 key (ring).

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};

/// One DER element: (tag, content, what follows it).
fn next(buf: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = buf.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (first as usize, rest)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n].iter().fold(0usize, |acc, b| (acc << 8) | *b as usize);
        (len, &rest[n..])
    };
    if rest.len() < len {
        return None;
    }
    Some((tag, &rest[..len], &rest[len..]))
}

/// The TBSCertificate fields up to and including validity: (serial, notAfter).
fn tbs_fields(cert_der: &[u8]) -> Option<(&[u8], DateTime<Utc>)> {
    let (0x30, cert, _) = next(cert_der)? else { return None };
    let (0x30, tbs, _) = next(cert)? else { return None };
    let (mut tag, mut field, mut rest) = next(tbs)?;
    if tag == 0xa0 {
        (tag, field, rest) = next(rest)?; // [0] version
    }
    let (0x02, serial) = (tag, field) else { return None };
    let (0x30, _sig_alg, rest) = next(rest)? else { return None };
    let (0x30, _issuer, rest) = next(rest)? else { return None };
    let (0x30, validity, _) = next(rest)? else { return None };
    let (_, _not_before, after) = next(validity)?;
    let (time_tag, not_after, _) = next(after)?;
    Some((serial, parse_time(time_tag, not_after)?))
}

/// When the certificate stops being valid.
pub fn not_after(cert_der: &[u8]) -> Option<DateTime<Utc>> {
    tbs_fields(cert_der).map(|(_, t)| t)
}

/// The serial number in hex (public: it is in every TLS handshake).
pub fn serial_hex(cert_der: &[u8]) -> Option<String> {
    tbs_fields(cert_der).map(|(s, _)| {
        let s = s.strip_prefix(&[0]).filter(|r| !r.is_empty()).unwrap_or(s);
        s.iter().map(|b| format!("{b:02x}")).collect()
    })
}

/// UTCTime (YYMMDDHHMMSSZ, 50–99 = 19xx) or GeneralizedTime (YYYYMMDDHHMMSSZ).
fn parse_time(tag: u8, raw: &[u8]) -> Option<DateTime<Utc>> {
    let s = std::str::from_utf8(raw).ok()?.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 if s.len() == 12 => {
            let yy: i32 = s[..2].parse().ok()?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, &s[2..])
        }
        0x18 if s.len() == 14 => (s[..4].parse().ok()?, &s[4..]),
        _ => return None,
    };
    if !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |i: usize| rest[i..i + 2].parse::<u32>().ok();
    let date = NaiveDate::from_ymd_opt(year, n(0)?, n(2)?)?;
    Some(Utc.from_utc_datetime(&date.and_hms_opt(n(4)?, n(6)?, n(8)?)?))
}

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let len = content.len();
    let mut out = vec![tag];
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes: Vec<u8> = len.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
    out.extend_from_slice(content);
    out
}

fn seq(parts: &[&[u8]]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

const OID_EC_PUBLIC_KEY: &[u8] = &[0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_P256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const OID_ECDSA_SHA256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const OID_EXTENSION_REQUEST: &[u8] = &[0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x0e];
const OID_SUBJECT_ALT_NAME: &[u8] = &[0x06, 0x03, 0x55, 0x1d, 0x11];

/// A new P-256 key (PKCS#8 DER) and a CSR for `domain` signed with it. The subject is empty and the
/// name is in subjectAltName, as Let's Encrypt wants.
pub fn key_and_csr(domain: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
        .map_err(|_| "couldn't make a key".to_string())?;
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng)
        .map_err(|_| "couldn't read the new key".to_string())?;
    let csr = csr_for(domain, &key, &rng)?;
    Ok((pkcs8.as_ref().to_vec(), csr))
}

/// The CertificationRequestInfo kwant signs (split out so a test can check the signature).
fn request_info(domain: &str, public_key: &[u8]) -> Vec<u8> {
    let spki = seq(&[&seq(&[OID_EC_PUBLIC_KEY, OID_P256]), &der(0x03, &[&[0u8][..], public_key].concat())]);
    let san = der(0x04, &seq(&[&der(0x82, domain.as_bytes())]));
    let extensions = seq(&[&seq(&[OID_SUBJECT_ALT_NAME, &san])]);
    let attribute = seq(&[OID_EXTENSION_REQUEST, &der(0x31, &extensions)]);
    seq(&[&der(0x02, &[0]), &seq(&[]), &spki, &der(0xa0, &attribute)])
}

fn csr_for(domain: &str, key: &EcdsaKeyPair, rng: &SystemRandom) -> Result<Vec<u8>, String> {
    let info = request_info(domain, key.public_key().as_ref());
    let sig = key.sign(rng, &info).map_err(|_| "couldn't sign the certificate request".to_string())?;
    Ok(seq(&[&info, &seq(&[OID_ECDSA_SHA256]), &der(0x03, &[&[0u8][..], sig.as_ref()].concat())]))
}

/// PEM with 64-character lines.
pub fn pem(label: &str, der: &[u8]) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1};

    /// A real Let's Encrypt-shaped leaf is not needed: a hand-built TBS with the same layout.
    fn fake_cert(serial: &[u8], not_after: (u8, &str)) -> Vec<u8> {
        let validity = seq(&[&der(0x17, b"250101000000Z"), &der(not_after.0, not_after.1.as_bytes())]);
        let tbs = seq(&[&der(0xa0, &der(0x02, &[2])), &der(0x02, serial), &seq(&[OID_ECDSA_SHA256]), &seq(&[]), &validity, &seq(&[])]);
        seq(&[&tbs, &seq(&[OID_ECDSA_SHA256]), &der(0x03, &[0, 1, 2])])
    }

    #[test]
    fn reads_not_after_and_serial_from_utc_and_generalized_times() {
        let c = fake_cert(&[0x00, 0xfa, 0x01], (0x17, "270305123456Z"));
        assert_eq!(not_after(&c).unwrap().to_rfc3339(), "2027-03-05T12:34:56+00:00");
        assert_eq!(serial_hex(&c).unwrap(), "fa01");
        let g = fake_cert(&[0x05], (0x18, "20510101000000Z"));
        assert_eq!(not_after(&g).unwrap().to_rfc3339(), "2051-01-01T00:00:00+00:00");
        assert_eq!(not_after(b"\x30\x05garbage"), None);
        assert_eq!(not_after(&[]), None);
    }

    #[test]
    fn long_lengths_round_trip() {
        let big = vec![7u8; 300];
        let encoded = der(0x04, &big);
        let (tag, content, rest) = next(&encoded).unwrap();
        assert_eq!((tag, content.len(), rest.len()), (0x04, 300, 0));
    }

    #[test]
    fn the_csr_names_the_domain_and_its_signature_checks_out() {
        let (pkcs8, csr) = key_and_csr("kwant.example.com").unwrap();
        let rng = SystemRandom::new();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &pkcs8, &rng).unwrap();
        let (0x30, body, []) = next(&csr).unwrap() else { panic!("not one SEQUENCE") };
        let (0x30, _, after_info) = next(body).unwrap() else { panic!("no info") };
        let info_len = body.len() - after_info.len();
        let info = &body[..info_len];
        assert_eq!(info, request_info("kwant.example.com", key.public_key().as_ref()).as_slice());
        let (0x30, _alg, rest) = next(after_info).unwrap() else { panic!("no alg") };
        let (0x03, sig, []) = next(rest).unwrap() else { panic!("no signature") };
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key.public_key().as_ref())
            .verify(info, &sig[1..])
            .expect("signature verifies");
        assert!(csr.windows(17).any(|w| w == b"kwant.example.com"));
    }

    #[test]
    fn pem_wraps_at_64() {
        let p = pem("CERTIFICATE", &[1u8; 100]);
        assert!(p.starts_with("-----BEGIN CERTIFICATE-----\n"));
        assert!(p.lines().all(|l| l.len() <= 64 || l.starts_with("-----")));
        assert!(p.ends_with("-----END CERTIFICATE-----\n"));
    }
}
