use crate::{Result, cbor, error};

pub struct Flags {
    pub up: bool,
    pub uv: bool,
    pub be: bool,
    pub bs: bool,
}

pub struct AuthenticatorData {
    pub rp_id_hash: Vec<u8>,
    pub flags: Flags,
    pub counter: u32,
    pub aaguid: Option<Vec<u8>>,
    pub credential_id: Option<Vec<u8>>,
    pub credential_public_key: Option<Vec<u8>>,
}

/// the cose key firefox 117 wrote for EdDSA: a map announced with 3 pairs that holds 4.
const BAD_EDDSA_CBOR: [u8; 17] =
    [0xa3, 0x01, 0x63, 0x4f, 0x4b, 0x50, 0x03, 0x27, 0x20, 0x67, 0x45, 0x64, 0x32, 0x35, 0x35, 0x31, 0x39];

/// `parseAuthenticatorData`. the public key keeps the bytes the authenticator sent where
/// simplewebauthn re-encodes the decoded map, the same bytes for the canonical cbor authenticators write.
pub fn parse(auth_data: &[u8]) -> Result<AuthenticatorData> {
    if auth_data.len() < 37 {
        return error(format!("Authenticator data was {} bytes, expected at least 37 bytes", auth_data.len()));
    }
    let rp_id_hash = auth_data[..32].to_vec();
    let flags_int = auth_data[32];
    let flags = Flags {
        up: flags_int & 1 != 0,
        uv: flags_int & (1 << 2) != 0,
        be: flags_int & (1 << 3) != 0,
        bs: flags_int & (1 << 4) != 0,
    };
    let at = flags_int & (1 << 6) != 0;
    let ed = flags_int & (1 << 7) != 0;
    let counter = u32::from_be_bytes([auth_data[33], auth_data[34], auth_data[35], auth_data[36]]);
    let mut pointer = 37;

    let (mut aaguid, mut credential_id, mut credential_public_key) = (None, None, None);
    if at {
        let Some(head) = auth_data.get(pointer..pointer + 18) else {
            return error("Authenticator data was too short for its attested credential data");
        };
        aaguid = Some(head[..16].to_vec());
        let length = usize::from(u16::from_be_bytes([head[16], head[17]]));
        pointer += 18;
        let Some(id) = auth_data.get(pointer..pointer + length) else {
            return error("Authenticator data was too short for its credential ID");
        };
        credential_id = Some(id.to_vec());
        pointer += length;

        let mut key_bytes = auth_data[pointer..].to_vec();
        if key_bytes.starts_with(&BAD_EDDSA_CBOR) {
            key_bytes[0] = 0xa4;
        }
        let (_, used) = cbor::decode_first(&key_bytes)?;
        credential_public_key = Some(key_bytes[..used].to_vec());
        pointer += used;
    }

    if ed {
        let (_, used) = cbor::decode_first(&auth_data[pointer..])?;
        pointer += used;
    }

    if auth_data.len() > pointer {
        return error("Leftover bytes detected while parsing authenticator data");
    }

    Ok(AuthenticatorData { rp_id_hash, flags, counter, aaguid, credential_id, credential_public_key })
}

/// `parseBackupFlags`: the device type and whether the credential is backed up.
pub fn backup_flags(flags: &Flags) -> Result<(&'static str, bool)> {
    let device_type = if flags.be { "multiDevice" } else { "singleDevice" };
    if !flags.be && flags.bs {
        return error("Single-device credential indicated that it was backed up, which should be impossible.");
    }
    Ok((device_type, flags.bs))
}

/// `matchExpectedRPID`.
pub fn match_rp_id(rp_id_hash: &[u8], expected: &str) -> Result<()> {
    if crate::sha256(expected.as_bytes()) == rp_id_hash { Ok(()) } else { error("Unexpected RP ID hash") }
}
