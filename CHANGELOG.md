# Changelog

## 0.2.1 (2026-12-13)

- Add the explicit crates.io documentation link to docs.rs.

## 0.2.0 (2026-12-13)

- `Environment::has_namespace(&self, root)` to query whether a namespace or top-level variable root is registered.
- `Program::as_constant(&self)` to inspect whether a compiled program constant-folded to a single literal `Value`.
- Bounded `ProgramCache::with_capacity`, `ProgramCache::capacity`, and `ProgramCache::clear`, plus double-checked compilation outside the cache write lock and poison recovery.
- `parse_decimal_literal(src)` fast-path helper for strict plain decimal literals within `MAX_LEN`.

## 0.1.0

First release.
