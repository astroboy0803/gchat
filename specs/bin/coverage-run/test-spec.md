# coverage-run 測試規格

## CR-T01：Profile 輸出隔離

Given 相對 work-dir 與不同的 cargo 工作目錄，When 執行 coverage pipeline，Then 編譯與測試階段均傳入 work-dir 內的絕對 LLVM_PROFILE_FILE，分別位於 build-profraw 與 profraw；merge 只包含測試資料。
單元／預設：`src/bin/coverage-run/test.rs`／`profiles_use_absolute_separate_build_and_test_directories`。FakeRunner 檢查環境並建立合成 profile；完成後刪除暫存目錄。

## 既有驗證

| 測試 | 類型／執行類別 | 驗證內容 |
|---|---|---|
| `parses_all_required_coverage_run_args` | 單元／預設 | 必要參數與錯誤 |
| `extracts_unique_test_executables_from_cargo_json` | 單元／預設 | 測試執行檔解析與去重 |
| `executes_full_coverage_pipeline_and_handles_stage_failures` | 單元／預設 | 完整合成 pipeline 與階段失敗，測後清理暫存目錄 |

以上測試皆位於 `src/bin/coverage-run/test.rs`，不執行真實 Chrome、不連網。

executes_full_coverage_pipeline_and_handles_stage_failures 另驗證失敗測試 stderr 的 boom 會包含於回傳錯誤；有效 Red→Green。測試輸出僅合成內容。
