///|
/// MoonBit implementation of the `celestia:hikari-qr/qr` world.
///
/// The contract is the same one hikari's Rust component implements
/// (`hikari/packages/wasm/qr`), so the two components are interchangeable from
/// the consumer's point of view. Encoding itself is delegated to
/// `allenli178/moon-qrcode`, a pure-MoonBit ISO/IEC 18004 Model 2 encoder
/// (versions 1-40, ECC L/M/Q/H, Reed-Solomon over GF(2^8), Annex J masking).
pub fn encode(
  text : String,
  options : @types.EncodeOptions?,
) -> Result[@types.QrCode, String] {
  // Contract default: ECC "m", version 0 (auto). An explicit version pins the
  // symbol so that a payload which does not fit is an error rather than a
  // silently larger symbol — the same rule the Rust implementation follows.
  let ecc = match options {
    None => @moon_qrcode.EcLevel::M
    Some(o) => match o.ecc {
      None => @moon_qrcode.EcLevel::M
      Some(l) => match l {
        @types.EccLevel::L => @moon_qrcode.EcLevel::L
        @types.EccLevel::M => @moon_qrcode.EcLevel::M
        @types.EccLevel::Q => @moon_qrcode.EcLevel::Q
        @types.EccLevel::H => @moon_qrcode.EcLevel::H
      }
    }
  }
  let (min_version, max_version) = match options {
    None => (1, 40)
    Some(o) => match o.version {
      None => (1, 40)
      Some(v) => {
        let n = v.to_int()
        if n == 0 { (1, 40) } else { (n, n) }
      }
    }
  }
  let qr = try {
    @moon_qrcode.encode(text, ec_level=ecc, min_version=min_version, max_version=max_version)
  } catch {
    e => return Err("qr encode: \{e.message()}")
  }
  Ok({
    size: qr.size().to_byte(),
    modules: qr.modules(),
    version: qr.version().value().to_byte(),
    ecc: match qr.ec_level() {
      @moon_qrcode.EcLevel::L => @types.EccLevel::L
      @moon_qrcode.EcLevel::M => @types.EccLevel::M
      @moon_qrcode.EcLevel::Q => @types.EccLevel::Q
      @moon_qrcode.EcLevel::H => @types.EccLevel::H
    },
  })
}
