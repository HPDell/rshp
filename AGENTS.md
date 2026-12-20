# Workspace 开发约定

## 项目结构

本仓库使用 Cargo Workspace 管理两个独立包：

- `rshp/`：公共 GPUI 矢量地图组件。
- `rshper/`：基于 `rshp` 的桌面矢量查看器。

根 `Cargo.toml` 只维护 Workspace 成员、共享包信息和 `[workspace.dependencies]`。根目录提交 `Cargo.lock`，`target/` 必须保留在 `.gitignore` 中。

## 依赖方向与职责

依赖方向始终为 `rshper → rshp`，禁止反向依赖。

- GPUI、GDAL、GEOS、PROJ 及相关 crate 的版本统一在 Workspace 根清单维护。
- 公共数据模型、矢量读取、几何处理、PROJ 重投影、图层树和地图组件放在 `rshp`。
- 文件选择器、CRS 数据库选择界面、菜单栏和应用状态放在 `rshper`。
- 两个包分别维护版本、测试和文档。

## 验证要求

小改动先运行对应包的测试：

```bash
cargo test -p rshp
cargo test -p rshper
```

每次合并前运行完整 Workspace 验证：

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p rshper
```

修改 `rshp` 后，除单元测试外，必须使用真实矢量文件运行 `rshper`，验证文件打开、图层显隐、CRS 选择、平移和缩放：

```bash
cargo run -p rshper -- rshp/examples/data/demo.geojson
```

涉及 GPUI 或原生库升级时，必须在 Linux 图形环境中增加 `rshper` 端到端验证。构建或测试产生的临时文件、截图和验证数据应放入 `target/` 并在完成后清理。

## 版本与发布

两个包的版本独立演进，不要求同步。标签格式：

```text
rshp-v0.2.0
rshper-v0.2.0
```

发布顺序始终为 `rshp → rshper`。发布 `rshper` 前，其 `rshper/Cargo.toml` 中声明的 `rshp` 依赖版本必须已经发布到 crates.io。

## CI

CI 按以下层次执行：

1. 根据变更路径运行对应包测试；`rshp` 变更同时触发 `rshper` 测试。
2. 合并前运行整个 Workspace 的格式、测试和 Clippy 检查。
3. 涉及 Workspace 清单、锁文件、GPUI 或原生库升级时，在 Linux 图形 self-hosted runner 上运行 `rshper` 的真实文件端到端验证。
