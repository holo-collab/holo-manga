//! The smallest piece of the DNS message format needed to ask for addresses and read the answer.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const A: u16 = 1;
pub const AAAA: u16 = 28;

/// A question for the addresses of `name` (type [`A`] or [`AAAA`]). The id is 0, as RFC 8484 asks.
pub fn query(name: &str, qtype: u16) -> Result<Vec<u8>, String> {
    let mut m = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("not a host name: {name}"));
        }
        m.push(label.len() as u8);
        m.extend_from_slice(label.as_bytes());
    }
    m.push(0);
    m.extend_from_slice(&qtype.to_be_bytes());
    m.extend_from_slice(&1u16.to_be_bytes());
    Ok(m)
}

fn skip_name(m: &[u8], mut i: usize) -> Option<usize> {
    loop {
        let b = *m.get(i)?;
        if b == 0 {
            return Some(i + 1);
        }
        if b & 0xC0 == 0xC0 {
            return Some(i + 2);
        }
        i += 1 + b as usize;
    }
}

/// The addresses in an answer message. An answer that says "no such name" (or any error) is an error.
pub fn addresses(m: &[u8]) -> Result<Vec<IpAddr>, String> {
    if m.len() < 12 {
        return Err("the lookup service's answer was cut short".into());
    }
    let rcode = m[3] & 0x0F;
    if rcode != 0 {
        return Err(format!("the lookup service says the name does not exist (code {rcode})"));
    }
    let (qd, an) = (u16::from_be_bytes([m[4], m[5]]) as usize, u16::from_be_bytes([m[6], m[7]]) as usize);
    let mut i = 12;
    for _ in 0..qd {
        i = skip_name(m, i).ok_or("bad question")? + 4;
    }
    let mut out = Vec::new();
    for _ in 0..an {
        i = skip_name(m, i).ok_or("bad answer")?;
        let h = m.get(i..i + 10).ok_or("bad answer")?;
        let (t, len) = (u16::from_be_bytes([h[0], h[1]]), u16::from_be_bytes([h[8], h[9]]) as usize);
        i += 10;
        let d = m.get(i..i + len).ok_or("bad answer")?;
        match (t, len) {
            (A, 4) => out.push(IpAddr::V4(Ipv4Addr::new(d[0], d[1], d[2], d[3]))),
            (AAAA, 16) => out.push(IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(d).unwrap()))),
            _ => {}
        }
        i += len;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_laid_out_by_the_format() {
        let q = query("api.site.example", A).unwrap();
        assert_eq!(&q[..12], &[0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&q[12..16], &[3, b'a', b'p', b'i']);
        assert_eq!(&q[q.len() - 5..], &[0, 0, 1, 0, 1]);
        assert!(query("bad..name", A).is_err());
    }

    #[test]
    fn an_answer_with_a_pointer_name_and_both_kinds_is_read() {
        let mut m = query("x.example", A).unwrap();
        m[2] = 0x81;
        m[3] = 0x80;
        m[7] = 3; // three answers
        // a CNAME (skipped), an A and an AAAA, names as pointers to the question
        m.extend_from_slice(&[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xC0, 12]);
        m.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 93, 184, 216, 34]);
        m.extend_from_slice(&[0xC0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16, 0x26, 6, 0x28, 0, 0x2, 0x20, 0, 1, 0x2, 0x48, 0x18, 0x93, 0x25, 0xc8, 0x19, 0x46]);
        let a = addresses(&m).unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0], "93.184.216.34".parse::<IpAddr>().unwrap());
        assert_eq!(a[1], "2606:2800:220:1:248:1893:25c8:1946".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn a_name_that_does_not_exist_is_an_error() {
        let mut m = query("nope.example", A).unwrap();
        m[2] = 0x81;
        m[3] = 0x83;
        assert!(addresses(&m).unwrap_err().contains("does not exist"));
        assert!(addresses(&[0; 4]).is_err());
    }
}
