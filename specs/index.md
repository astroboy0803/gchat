# 程式與 SDD 索引

查找程式對應的主要規格；格式與維護依[程式與 SDD 索引規範](../standards/sdd/source-index.md)。

計算 SHA-256：在 repo 根目錄執行 `shasum -a 256 <程式路徑>`。

| 程式檔案路徑 | SHA-256 | 主要 SDD 文件路徑 |
|---|---|---|
| [src/bin/coverage-gate.rs](../src/bin/coverage-gate.rs) | `760f6365ebd0413a88f4e4cfaa996ee07b5c83a8c42ebacd4ee9b332e2844dd1` | [specs/bin/coverage-gate/spec.md](bin/coverage-gate/spec.md) |
| [src/bin/coverage-run.rs](../src/bin/coverage-run.rs) | `cf50978aaa003ea2aaae5f0db69d52b0203e8ec2ff003d05121e9acd5e0bb4a3` | [specs/bin/coverage-run/spec.md](bin/coverage-run/spec.md) |
| [src/cdp/mod.rs](../src/cdp/mod.rs) | `6adc7ccc0f85cf534498f6dd09dc7b8c0524c12dad0cf72e422683e27ee215f3` | [specs/cdp/spec.md](cdp/spec.md) |
| [src/chrome/mod.rs](../src/chrome/mod.rs) | `9e884ab1d676512d3c534104fc531f398623e2bb732739dd90d56d20d15480f9` | [specs/chrome/spec.md](chrome/spec.md) |
| [src/cli/mod.rs](../src/cli/mod.rs) | `b00270428f5c89c00108ec48fff2ce860803b7df4aa6f1c3bd1702c181b439a7` | [specs/cli/spec.md](cli/spec.md) |
| [src/daemon/mod.rs](../src/daemon/mod.rs) | `36ec380954aed56fce180bf9443fe9a40a542454311fac1128375a6e641d30cd` | [specs/daemon/spec.md](daemon/spec.md) |
| [src/gemini/mod.rs](../src/gemini/mod.rs) | `bdcfd44b9d5a0f38c54868d3c90f0f587ee9eea7be0c2c899ad5493dbfc05a8a` | [specs/gemini/spec.md](gemini/spec.md) |
| [src/lib.rs](../src/lib.rs) | `38036c3b92495fb6b1ebef7c581eede7b55db5b7f13f24521c01807a146b86f2` | [specs/cli/spec.md](cli/spec.md) |
| [src/main.rs](../src/main.rs) | `3ff19b6e1de0094597bdb47ee8ef06befd50617bb0c1dca71319cb6c277f96dc` | [specs/cli/spec.md](cli/spec.md) |
| [src/session/mod.rs](../src/session/mod.rs) | `80ee03661e400c3eb1929a575b06885a72230b56a57657d8d9b77b1b4812e4a6` | [specs/session/spec.md](session/spec.md) |
| [src/tools/atomic_file.rs](../src/tools/atomic_file.rs) | `b9b9c14e1ec622668973b419962d590ff5cbd080cf55528fedf5f4c20b0512d5` | [specs/tools/atomic_file/spec.md](tools/atomic_file/spec.md) |
| [src/tools/file_lock.rs](../src/tools/file_lock.rs) | `271e8446dbcb1d097cb5c4e3c98f4cf34d2d7f255871afa43c3b931cb9495f03` | [specs/tools/file_lock/spec.md](tools/file_lock/spec.md) |
| [src/tools/mod.rs](../src/tools/mod.rs) | `ba92260e0adf0f46702e59f0cfd884d8ca6cf39690027011184c1728353fcb0e` | [specs/tools/atomic_file/spec.md](tools/atomic_file/spec.md) |
