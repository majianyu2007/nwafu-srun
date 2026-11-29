use hmac::{Hmac, Mac};
use md5::{Digest as Md5Digest, Md5};
use serde::Serialize;
use sha1::Sha1;

const PADCHAR: u8 = b'=';
const ALPHA: &[u8; 64] = b"LVoJPiCN2R8G90yg+hmFHuacZ1OWMnrsSTXkYpUq/3dlbfKwv6xztjI7DeBE45QA";

type HmacMd5 = Hmac<Md5>;

/// Computes HMAC-MD5(token, password) as lowercase hex (Srun portal password hash).
pub fn hmac_md5_hex(password: &str, token: &str) -> String {
    let mut mac =
        HmacMd5::new_from_slice(token.as_bytes()).expect("HMAC accepts keys of any size");
    mac.update(password.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Computes SHA-1 of `value` as lowercase hex (Srun chksum).
pub fn sha1_hex(value: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

/// Computes MD5 of `value` as lowercase hex (used by self-service password SSO).
pub fn md5_hex(value: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

fn ordat(msg: &[u8], idx: usize) -> u32 {
    msg.get(idx).copied().map(u32::from).unwrap_or(0)
}

fn sencode(msg: &[u8], append_len: bool) -> Vec<u32> {
    let l = msg.len();
    let mut pwd = Vec::with_capacity(l.div_ceil(4) + usize::from(append_len));
    let mut i = 0;
    while i < l {
        let val = ordat(msg, i)
            | (ordat(msg, i + 1) << 8)
            | (ordat(msg, i + 2) << 16)
            | (ordat(msg, i + 3) << 24);
        pwd.push(val);
        i += 4;
    }
    if append_len {
        pwd.push(l as u32);
    }
    pwd
}

fn lencode(msg: &[u32], trim_len: bool) -> Vec<u8> {
    let l = msg.len();
    if l == 0 {
        return Vec::new();
    }
    let mut ll = ((l - 1) << 2) as u32;
    if trim_len {
        let m = msg[l - 1];
        if m + 3 < ll || m > ll {
            return Vec::new();
        }
        ll = m;
    }
    let mut res = Vec::with_capacity(l * 4);
    for &word in msg {
        res.push((word & 0xff) as u8);
        res.push(((word >> 8) & 0xff) as u8);
        res.push(((word >> 16) & 0xff) as u8);
        res.push(((word >> 24) & 0xff) as u8);
    }
    if trim_len {
        res.truncate(ll as usize);
    }
    res
}

/// Implements Srun's custom XXTEA-like encryption, returning raw bytes.
pub fn xencode(msg: &[u8], key: &[u8]) -> Vec<u8> {
    if msg.is_empty() {
        return Vec::new();
    }
    let mut pwd = sencode(msg, true);
    let mut pwdk = sencode(key, false);
    if pwdk.len() < 4 {
        pwdk.resize(4, 0);
    }

    let n = pwd.len() - 1;
    let mut z = pwd[n];
    let mut y: u32;
    let c: u32 = 0x8601_4019 | 0x1836_39A0;
    let mut q = (6.0 + 52.0 / ((n + 1) as f64)).floor() as u32;
    let mut d: u32 = 0;

    while q > 0 {
        d = d.wrapping_add(c & (0x8CE0_D9BF | 0x731F_2640));
        let e = (d >> 2) & 3;
        for p in 0..n {
            y = pwd[p + 1];
            let mut m = (z >> 5) ^ (y << 2);
            m = m.wrapping_add(((y >> 3) ^ (z << 4)) ^ (d ^ y));
            m = m.wrapping_add(pwdk[((p as u32 & 3) ^ e) as usize] ^ z);
            pwd[p] = pwd[p].wrapping_add(m & (0xEFB8_D130 | 0x1047_2ECF));
            z = pwd[p];
        }
        let p = n;
        y = pwd[0];
        let mut m = (z >> 5) ^ (y << 2);
        m = m.wrapping_add(((y >> 3) ^ (z << 4)) ^ (d ^ y));
        m = m.wrapping_add(pwdk[((p as u32 & 3) ^ e) as usize] ^ z);
        pwd[n] = pwd[n].wrapping_add(m & (0xBB39_0742 | 0x44C6_F8BD));
        z = pwd[n];
        q -= 1;
    }

    lencode(&pwd, false)
}

/// Implements Srun's custom Base64 encoding scheme over arbitrary bytes.
pub fn js_base64(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = Vec::with_capacity(input.len().div_ceil(3) * 4);
    let imax = input.len() - (input.len() % 3);
    let mut i = 0;
    while i < imax {
        let b10 = ((input[i] as usize) << 16)
            | ((input[i + 1] as usize) << 8)
            | (input[i + 2] as usize);
        out.push(ALPHA[b10 >> 18]);
        out.push(ALPHA[(b10 >> 12) & 63]);
        out.push(ALPHA[(b10 >> 6) & 63]);
        out.push(ALPHA[b10 & 63]);
        i += 3;
    }
    let rem = input.len() - imax;
    if rem == 1 {
        let b10 = (input[imax] as usize) << 16;
        out.push(ALPHA[b10 >> 18]);
        out.push(ALPHA[(b10 >> 12) & 63]);
        out.push(PADCHAR);
        out.push(PADCHAR);
    } else if rem == 2 {
        let b10 = ((input[imax] as usize) << 16) | ((input[imax + 1] as usize) << 8);
        out.push(ALPHA[b10 >> 18]);
        out.push(ALPHA[(b10 >> 12) & 63]);
        out.push(ALPHA[(b10 >> 6) & 63]);
        out.push(PADCHAR);
    }
    String::from_utf8(out).expect("custom base64 alphabet is ASCII")
}

#[derive(Serialize)]
struct LoginInfoPayload<'a> {
    username: &'a str,
    password: &'a str,
    ip: &'a str,
    acid: &'a str,
    enc_ver: &'a str,
}

/// Builds `{SRBX1}...` portal info parameter.
pub fn build_info_string(
    username: &str,
    password: &str,
    ip: &str,
    acid: &str,
    challenge: &str,
) -> Result<String, serde_json::Error> {
    let payload = LoginInfoPayload {
        username,
        password,
        ip,
        acid,
        enc_ver: "srun_bx1",
    };
    let json_bytes = serde_json::to_vec(&payload)?;
    let encoded = js_base64(&xencode(&json_bytes, challenge.as_bytes()));
    Ok(format!("{{SRBX1}}{encoded}"))
}

/// Builds SHA-1 checksum parameter matching Srun's `chksumAdd`.
pub fn build_chksum(
    challenge: &str,
    username: &str,
    md5_hex: &str,
    acid: &str,
    ip: &str,
    info: &str,
) -> String {
    let raw = format!(
        "{challenge}{username}{challenge}{md5_hex}{challenge}{acid}{challenge}{ip}{challenge}200{challenge}1{challenge}{info}"
    );
    sha1_hex(&raw)
}
