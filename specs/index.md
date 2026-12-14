# 程式與 SDD 索引

查找程式對應的主要規格；格式與維護依[程式與 SDD 索引規範](../standards/sdd/source-index.md)。

計算 SHA-256：在 repo 根目錄執行 `shasum -a 256 <程式路徑>`。

| 程式檔案路徑 | SHA-256 | 主要 SDD 文件路徑 |
|---|---|---|
| [src/bin/coverage-gate.rs](../src/bin/coverage-gate.rs) | `1a6fe7d8886ced9754e6bfb78e79bba9f435a3f256df80f8cd2f120c1a10e47b` | [specs/bin/coverage-gate/spec.md](bin/coverage-gate/spec.md) |
| [src/bin/coverage-run.rs](../src/bin/coverage-run.rs) | `2844676e0e11bb1709b0e51a88df49ce498130a7c9f850819c24a08bc32f816e` | [specs/bin/coverage-run/spec.md](bin/coverage-run/spec.md) |
| [src/cdp/mod.rs](../src/cdp/mod.rs) | `09409e702c78f34667456c94ae5ef0407b8d6ad00f2c221a12f1f5f493e9219e` | [specs/cdp/spec.md](cdp/spec.md) |
| [src/chrome/mod.rs](../src/chrome/mod.rs) | `9e884ab1d676512d3c534104fc531f398623e2bb732739dd90d56d20d15480f9` | [specs/chrome/spec.md](chrome/spec.md) |
| [src/cli/mod.rs](../src/cli/mod.rs) | `c51ba1e9b685c8a9490b4e1a215759d35cd50ed41d349f560f41b44d583ad3f9` | [specs/cli/spec.md](cli/spec.md) |
| [src/daemon/mod.rs](../src/daemon/mod.rs) | `36ec380954aed56fce180bf9443fe9a40a542454311fac1128375a6e641d30cd` | [specs/daemon/spec.md](daemon/spec.md) |
| [src/gemini/mod.rs](../src/gemini/mod.rs) | `26aa702b9ce20c62ac7d9067fae54280ce96068ef2e2d08902f24e66b25a4abd` | [specs/gemini/spec.md](gemini/spec.md) |
| [src/lib.rs](../src/lib.rs) | `38036c3b92495fb6b1ebef7c581eede7b55db5b7f13f24521c01807a146b86f2` | [specs/cli/spec.md](cli/spec.md) |
| [src/main.rs](../src/main.rs) | `3ff19b6e1de0094597bdb47ee8ef06befd50617bb0c1dca71319cb6c277f96dc` | [specs/cli/spec.md](cli/spec.md) |
| [src/session/mod.rs](../src/session/mod.rs) | `3cdf27a0a1abfd26c2b4b0dde4e9b6e54067fe82001392801289f6dcb77b8b28` | [specs/session/spec.md](session/spec.md) |
| [src/tools/atomic_file.rs](../src/tools/atomic_file.rs) | `e9c2433ce14f714e84b17b184bfe2ab644cba099fb81d826a2ec8c8142bf5288` | [specs/tools/atomic_file/spec.md](tools/atomic_file/spec.md) |
| [src/tools/file_lock.rs](../src/tools/file_lock.rs) | `effb2dd0c5c390f8a406e7f127b645a8043c43848e5ad4593c0e94596db553b8` | [specs/tools/file_lock/spec.md](tools/file_lock/spec.md) |
| [src/tools/mod.rs](../src/tools/mod.rs) | `ba92260e0adf0f46702e59f0cfd884d8ca6cf39690027011184c1728353fcb0e` | [specs/tools/atomic_file/spec.md](tools/atomic_file/spec.md) |
