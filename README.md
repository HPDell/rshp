# rshp Workspace

该 Workspace 包含两个独立版本、独立测试和独立发布的包：

- `rshp/`：GPUI 矢量地图公共组件，负责 GDAL 数据读取、GEOS 几何处理、PROJ 重投影、图层树和地图视口。
- `rshper/`：桌面矢量查看器，负责文件选择器、CRS 数据库选择界面和应用状态。

依赖方向保持为 `rshper → rshp`。公共组件不得依赖应用。GPUI、GDAL、GEOS、PROJ 及相关 Rust crate 的版本统一在根 `Cargo.toml` 的 `[workspace.dependencies]` 中维护。

## 构建与验证

根目录的 `Cargo.lock` 应提交到版本控制，构建和 CI 使用同一份锁文件。`target/` 已加入 `.gitignore`。

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p rshper
```

小改动先运行对应包的测试：

```bash
cargo test -p rshp
cargo test -p rshper
```

合并前运行完整 Workspace 验证。修改 `rshp` 后，还应使用真实文件运行 `rshper`，检查文件打开、图层显隐、CRS 选择、平移和缩放：

```bash
cargo run -p rshper -- rshp/examples/data/demo.geojson
```

涉及 GPUI 或原生库升级时，必须在 Linux 图形环境中增加上述端到端验证。

## 原生依赖

Linux 需要 GDAL、GEOS、PROJ、PROJ 数据库、Clang，以及 GPUI 使用的图形开发库。Ubuntu 可安装：

```bash
sudo apt-get install \
  libgdal-dev libgeos-dev libproj-dev proj-data libclang-dev \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libfontconfig1-dev libfreetype6-dev libxcb1-dev
```

## 版本与发布

两个包的版本独立演进，不要求同步。标签格式：

```text
rshp-v0.2.0
rshper-v0.2.0
```

发布顺序始终为 `rshp → rshper`。发布 `rshper` 前，其 `rshper/Cargo.toml` 中声明的 `rshp` 版本必须已经发布到 crates.io。

## CI

`.github/workflows/ci.yml` 先按变更路径运行对应包测试，再执行完整 Workspace 检查。涉及 Workspace 清单或锁文件变化时，还会在带图形环境的 Linux self-hosted runner 上启动 `rshper` 并打开真实矢量文件。
