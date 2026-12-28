///|
/// Record fields renamed by the escape stage have to be renamed consistently,
/// so this implementation reads the escaped spelling.
pub fn sum(o : @api.Opts) -> UInt { o.extend_ + o.nobreak_ }
