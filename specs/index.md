# 程式與 SDD 索引

查找程式對應的主要規格；格式與維護依[程式與 SDD 索引規範](../standards/sdd/source-index.md)。

計算 SHA-256：在 repo 根目錄執行 `shasum -a 256 <程式路徑>`。

| 程式檔案路徑 | SHA-256 | 主要 SDD 文件路徑 |
|---|---|---|
| [src/cdp/mod.rs](../src/cdp/mod.rs) | `b7e290d3177560d2a7e383bbc798b63d717c7bbc432456d73c44eac78cf03b64` | [specs/cdp/spec.md](cdp/spec.md) |
| [src/chrome/mod.rs](../src/chrome/mod.rs) | `27e5e7306e21d03082d8c6ad4c0d54dda82c0e8a71312b89cd05f3f5fe07cfb8` | [specs/chrome/spec.md](chrome/spec.md) |
| [src/cli/mod.rs](../src/cli/mod.rs) | `f58a93af67b4429ca47d957d8633db9bc1c6dc840c4d59be2043aece4d5f6705` | [specs/cli/spec.md](cli/spec.md) |
| [src/daemon/mod.rs](../src/daemon/mod.rs) | `8696609a547f2191fcfec290c5d4ce534e686e1497f3ed0a88713ecaa6d57e69` | [specs/daemon/spec.md](daemon/spec.md) |
| [src/gemini/mod.rs](../src/gemini/mod.rs) | `0806d72429a7bd9b68989e9dfe35362c28d8ac7ef530e89e0523377c28789b5d` | [specs/gemini/spec.md](gemini/spec.md) |
| [src/lib.rs](../src/lib.rs) | `38036c3b92495fb6b1ebef7c581eede7b55db5b7f13f24521c01807a146b86f2` | [specs/cli/spec.md](cli/spec.md) |
| [src/main.rs](../src/main.rs) | `3722c6f42047e1e808e1894666ef13ca8b46116a8945d8c3883fb1cd2fe34543` | [specs/cli/spec.md](cli/spec.md) |
| [src/session/mod.rs](../src/session/mod.rs) | `3cdf27a0a1abfd26c2b4b0dde4e9b6e54067fe82001392801289f6dcb77b8b28` | [specs/session/spec.md](session/spec.md) |
| [src/tools/atomic_file.rs](../src/tools/atomic_file.rs) | `e9c2433ce14f714e84b17b184bfe2ab644cba099fb81d826a2ec8c8142bf5288` | [specs/tools/atomic_file/spec.md](tools/atomic_file/spec.md) |
| [src/tools/file_lock.rs](../src/tools/file_lock.rs) | `effb2dd0c5c390f8a406e7f127b645a8043c43848e5ad4593c0e94596db553b8` | [specs/tools/file_lock/spec.md](tools/file_lock/spec.md) |
| [src/tools/mod.rs](../src/tools/mod.rs) | `ba92260e0adf0f46702e59f0cfd884d8ca6cf39690027011184c1728353fcb0e` | [specs/tools/atomic_file/spec.md](tools/atomic_file/spec.md) |
