# rshper

`rshper` 是使用 `rshp` 和 GPUI 开发的桌面矢量数据查看器。

## 功能

- 通过系统文件选择器或命令行打开 Shapefile、GeoJSON、GeoPackage 等文件。
- GeoPackage 多图层全部加载，默认只显示第一个图层，不创建业务图层组。
- 图层树指示器支持逐图层显隐，点击图层名称打开对应属性表。
- 属性表显示 FID 和全部字段，支持空值、数字、列表字段、横向滚动和分页。
- 属性表可通过 `Attributes` 菜单展开或隐藏，也可使用面板上的 `Hide` 收起。
- 地图支持平移、滚轮缩放和 Fit。
- 首次打开文件时采用第一个图层的 CRS，后续文件沿用当前显示 CRS。
- 读取 PROJ 数据库，支持按编码、名称、地区和投影方法搜索全部 CRS，分页选择并重投影。

## 运行

从 Workspace 根目录运行：

```bash
cargo run -p rshper
cargo run -p rshper -- rshp/examples/data/demo.geojson
```

点击 `CRS` 打开坐标系选择器，输入编码、名称、地区或投影方法进行搜索，使用 `Previous` 和 `Next` 翻页。

## 测试

```bash
cargo test -p rshper
cargo clippy -p rshper --all-targets -- -D warnings
```

测试包括真实矢量数据读取、默认 CRS、首图层显隐、PROJ 数据库搜索、CRS 面板翻页与选择，以及地图交互。涉及 GPUI 或原生库升级时，还需在 Linux 图形环境中启动应用并进行端到端验证。

## 发布

`rshper` 独立维护版本，标签使用 `rshper-v<version>`，例如 `rshper-v0.2.0`。

发布前必须确认 `rshper/Cargo.toml` 中声明的 `rshp` 版本已经发布到 crates.io，然后执行：

```bash
cargo test -p rshper
cargo publish -p rshper
git tag rshper-v0.2.0
```
