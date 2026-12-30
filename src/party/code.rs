use super::*;

pub fn new_code() -> Result<String> {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes).map_err(|error| anyhow!("No random numbers: {error}"))?;
    Ok(spaced(bytes.iter().map(|byte| LETTERS[usize::from(byte % 32)] as char)))
}

fn spaced(letters: impl Iterator<Item = char>) -> String {
    let mut code: String = letters.collect();
    code.insert(LENGTH / 2, '-');
    code
}

pub fn read_code(text: &str) -> Option<String> {
    let text = text.rsplit_once("party/").map_or(text, |(_, code)| code);
    let mut letters = Vec::new();
    for c in text.trim().to_uppercase().chars() {
        match c {
            '-' | ' ' => continue,
            'O' => letters.push('0'),
            'I' | 'L' => letters.push('1'),
            c if c.is_ascii() && LETTERS.contains(&(c as u8)) => letters.push(c),
            _ => return None,
        }
    }
    (letters.len() == LENGTH).then(|| spaced(letters.into_iter()))
}

pub fn link(code: &str) -> String {
    format!("{LINK}{code}")
}

pub fn invitation(code: &str) -> String {
    format!("Join me in Komado. The code is {code}\n{}", link(code))
}

pub(super) fn keys(code: &str) -> Result<(SecretKey, [u8; 32])> {
    let params = Params::new(32 << 10, 3, 1, Some(64)).map_err(|error| anyhow!("{error}"))?;
    let mut bytes = [0; 64];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(code.as_bytes(), b"komado party 1", &mut bytes)
        .map_err(|error| anyhow!("{error}"))?;
    let (key, token) = bytes.split_at(32);
    Ok((SecretKey::from_bytes(key.try_into()?), token.try_into()?))
}
