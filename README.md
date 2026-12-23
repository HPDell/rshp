# rshp

`rshp` 是一个基于 Rust、GPUI、GDAL、GEOS 和 PROJ 的矢量地图 Workspace，包含公共地图组件库和桌面矢量查看器 `rshper`。

主要功能：

- 读取 Shapefile、GeoJSON、GeoPackage 等 GDAL 支持的矢量格式。
- 使用 GEOS 检查并修复几何，使用 PROJ 转换坐标参考系。
- 绘制点、线、面、多部件几何和多边形洞。
- 地图平移、以鼠标位置为中心缩放，以及按可见范围 Fit。
- 树形图层模型，支持图层组、图层 CRUD、关系调整和显隐控制。
- 矢量属性表，支持动态字段列、空值、数字、列表字段和分页浏览。
- tmap 风格符号系统，支持点/线/面样式、图片符号、透明度，以及固定值、连续曲线、分级直方图和离散类别映射。
- 基于 GPUI Kit 的紧凑界面控件，采用 Zed One Light 配色。
- 读取 PROJ 数据库，搜索并选择其中的坐标参考系。

## 目录

```text
.
├── Cargo.toml                 # Workspace 与共享依赖版本
├── Cargo.lock                 # 可复现构建锁文件
├── AGENTS.md                  # 开发、验证与发布约定
├── rshp/                      # 公共地图组件库
│   ├── Cargo.toml
│   ├── README.md
│   ├── src/
│   │   ├── lib.rs             # 公共 API 导出
│   │   ├── vector.rs          # GDAL/GEOS/PROJ 数据读取与转换
│   │   ├── layer_tree.rs      # 树形图层模型
│   │   ├── map_view.rs        # GPUI 地图组件
│   │   ├── symbology.rs       # tmap 风格符号与属性映射
│   │   ├── renderer.rs        # 几何符号和图片渲染
│   │   └── viewport.rs        # 视口和坐标转换
│   ├── examples/
│   │   ├── viewer.rs
│   │   └── data/demo.geojson
│   └── tests/
├── rshper/                    # 桌面矢量查看器
│   ├── Cargo.toml
│   ├── README.md
│   └── src/
│       ├── main.rs            # 应用入口
│       ├── app.rs             # 菜单、图层列表和应用状态
│       ├── symbology.rs       # 可视化要素与映射编辑器
│       └── crs.rs             # PROJ 数据库读取与查询
└── .github/workflows/ci.yml   # 分层 CI
```

两个包分别维护版本、测试和文档，依赖方向保持为 `rshper → rshp`。

## 环境要求

- 当前 stable Rust 工具链。
- GDAL、GEOS、PROJ 及 PROJ 数据库。
- Clang 和 GPUI 所需的桌面图形开发库。

Ubuntu 可安装：

```bash
sudo apt-get install \
  libgdal-dev libgeos-dev libproj-dev proj-data libclang-dev \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libfontconfig1-dev libfreetype6-dev libxcb1-dev
```

## 获取与构建

```bash
git clone git@github.com:HPDell/rshp.git
cd rshp
cargo build --workspace --locked
```

根目录的 `Cargo.lock` 已提交，建议使用 `--locked` 进行可复现构建。`rshper` 的构建脚本会自动检测 `CONDA_PREFIX` 或 `gdal-config --prefix`，用于原生库链接和运行时搜索路径。

## 使用 rshper

启动后通过 `Open` 选择矢量文件：

```bash
cargo run -p rshper
```

也可以在启动时直接打开文件：

```bash
cargo run -p rshper -- /path/to/data.gpkg
```

界面操作：

- `Open`：打开矢量数据文件。
- `Layers`：显示图层组层级，复选框控制显隐，组支持展开/折叠，整个面板也可隐藏。
- `Attributes`：展开或隐藏属性表，支持分页浏览；面板上的 `Hide` 可将其收起。
- `CRS`：打开 PROJ 坐标系选择器。
- 鼠标拖拽：平移地图。
- 鼠标滚轮：以光标位置为中心缩放。
- 地图右下角的 `+`、`-`：按固定倍率缩放。
- 地图右下角的 `Fit`：适应当前可见图层的范围。

GeoPackage 中的全部图层都会加载，但默认只显示第一个图层，不创建业务图层组。无文件或单图层时，图层树默认隐藏；多图层文件自动展开图层树。属性表默认折叠。第一次打开文件时，显示 CRS 与第一个图层一致；后续文件沿用当前显示 CRS。

CRS 选择器支持按编码、名称、地区和投影方法搜索，例如：

```text
EPSG:4547
Mercator
China
```

使用方向键和回车或鼠标选择结果完成重投影，按 `Esc` 关闭选择器。

## 使用 rshp 组件

`rshp` 提供 `VectorDataset`、`LayerTree`、`MapView` 和 `Viewport` 等公共 API。最小示例：

```rust
use rshp::{MapView, VectorDataset};

let dataset = VectorDataset::open("data.gpkg")?;
let mut map_view = MapView::new(dataset);
let entity = cx.new(|_| map_view);
```

通过图层树管理数据：

```rust
let root = map_view.tree().root();
let group = map_view.add_group(root, "基础图层", cx)?;
map_view.attach_layer(group, layer_id, cx)?;
map_view.set_group_visible(group, false, cx)?;
```

切换显示坐标系：

```rust
map_view.set_crs("EPSG:3857", cx)?;
```

更多接口和发布说明见 [rshp/README.md](rshp/README.md)，应用使用说明见 [rshper/README.md](rshper/README.md)。

## 运行组件示例

```bash
cargo run -p rshp --example viewer
cargo run -p rshp --example viewer -- rshp/examples/data/demo.geojson
```

## 开发

该 Workspace 包含两个独立版本、独立测试和独立发布的包：

- `rshp/`：GPUI 矢量地图公共组件，负责 GDAL 数据读取、GEOS 几何处理、PROJ 重投影、图层树和地图视口。
- `rshper/`：桌面矢量查看器，负责文件选择器、CRS 数据库选择界面和应用状态。

依赖方向保持为 `rshper → rshp`。公共组件不得依赖应用。GPUI、GDAL、GEOS、PROJ 及相关 Rust crate 的版本统一在根 `Cargo.toml` 的 `[workspace.dependencies]` 中维护。

### 构建与验证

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

### 原生依赖

Linux 需要 GDAL、GEOS、PROJ、PROJ 数据库、Clang，以及 GPUI 使用的图形开发库。Ubuntu 可安装：

```bash
sudo apt-get install \
  libgdal-dev libgeos-dev libproj-dev proj-data libclang-dev \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libfontconfig1-dev libfreetype6-dev libxcb1-dev
```

### 版本与发布

两个包的版本独立演进，不要求同步。标签格式：

```text
rshp-v0.2.0
rshper-v0.2.0
```

发布顺序始终为 `rshp → rshper`。发布 `rshper` 前，其 `rshper/Cargo.toml` 中声明的 `rshp` 版本必须已经发布到 crates.io。

### CI

`.github/workflows/ci.yml` 由推送到 `master` 或以 `master` 为目标的拉取请求触发。Linux、Windows 和 macOS 都构建并测试完整 Workspace。Linux 还按变更路径运行对应包测试。涉及 Workspace 清单或锁文件变化的拉取请求会在带图形环境的 Linux self-hosted runner 上启动 `rshper` 并打开真实矢量文件。
