use std::{collections::BTreeMap, path::PathBuf};

use thiserror::Error;

use crate::{MapBounds, MapError, VectorDataset, VectorLayer};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct GroupId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LayerId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayerTreeNode {
    Group(GroupId),
    Layer(LayerId),
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum LayerTreeError {
    #[error("unknown layer group: {0:?}")]
    UnknownGroup(GroupId),
    #[error("unknown vector layer: {0:?}")]
    UnknownLayer(LayerId),
    #[error("the root group cannot be detached, removed, or attached")]
    RootGroup,
    #[error("attaching this group would create a cycle")]
    Cycle,
}

#[derive(Clone, Debug)]
pub struct DatasetMetadata {
    pub path: PathBuf,
    pub target_crs: String,
    pub feature_count: usize,
    pub repaired_count: usize,
}

#[derive(Clone, Debug)]
pub struct LayerGroup {
    pub id: GroupId,
    pub name: String,
    pub visible: bool,
    children: Vec<LayerTreeNode>,
}

impl LayerGroup {
    pub fn children(&self) -> &[LayerTreeNode] {
        &self.children
    }
}

#[derive(Clone, Debug)]
pub struct LayerNode {
    pub id: LayerId,
    pub data: VectorLayer,
    pub visible: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GroupUpdate {
    pub name: Option<String>,
    pub visible: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct LayerTree {
    root: GroupId,
    groups: BTreeMap<GroupId, LayerGroup>,
    layers: BTreeMap<LayerId, LayerNode>,
    next_id: u64,
    metadata: Option<DatasetMetadata>,
}

impl Default for LayerTree {
    fn default() -> Self {
        Self::new("Layers")
    }
}

impl LayerTree {
    pub fn new(name: impl Into<String>) -> Self {
        let root = GroupId(0);
        let mut groups = BTreeMap::new();
        groups.insert(
            root,
            LayerGroup {
                id: root,
                name: name.into(),
                visible: true,
                children: Vec::new(),
            },
        );
        Self {
            root,
            groups,
            layers: BTreeMap::new(),
            next_id: 1,
            metadata: None,
        }
    }

    pub fn from_dataset(dataset: VectorDataset) -> Self {
        let name = dataset
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let metadata = DatasetMetadata {
            path: dataset.path,
            target_crs: dataset.target_crs,
            feature_count: dataset.feature_count,
            repaired_count: dataset.repaired_count,
        };
        let mut tree = Self::new(name);
        tree.metadata = Some(metadata);
        for layer in dataset.layers {
            tree.add_layer(tree.root, layer)
                .expect("the root group always exists");
        }
        tree
    }

    pub fn root(&self) -> GroupId {
        self.root
    }

    pub fn metadata(&self) -> Option<&DatasetMetadata> {
        self.metadata.as_ref()
    }

    pub fn group(&self, id: GroupId) -> Option<&LayerGroup> {
        self.groups.get(&id)
    }

    pub fn groups(&self) -> impl Iterator<Item = &LayerGroup> {
        self.groups.values()
    }

    pub fn layer(&self, id: LayerId) -> Option<&VectorLayer> {
        self.layers.get(&id).map(|node| &node.data)
    }

    pub fn layer_node(&self, id: LayerId) -> Option<&LayerNode> {
        self.layers.get(&id)
    }

    pub fn layers(&self) -> impl Iterator<Item = &LayerNode> {
        self.layers.values()
    }

    pub fn feature_count(&self) -> usize {
        self.layers
            .values()
            .map(|node| node.data.features.len())
            .sum()
    }

    pub fn add_group(
        &mut self,
        parent: GroupId,
        name: impl Into<String>,
    ) -> Result<GroupId, LayerTreeError> {
        self.ensure_group(parent)?;
        let id = GroupId(self.allocate_id());
        let group = LayerGroup {
            id,
            name: name.into(),
            visible: true,
            children: Vec::new(),
        };
        self.groups.insert(id, group);
        self.groups
            .get_mut(&parent)
            .expect("group existence checked")
            .children
            .push(LayerTreeNode::Group(id));
        Ok(id)
    }

    pub fn update_group(&mut self, id: GroupId, update: GroupUpdate) -> Result<(), LayerTreeError> {
        let group = self.group_mut(id)?;
        if let Some(name) = update.name {
            group.name = name;
        }
        if let Some(visible) = update.visible {
            group.visible = visible;
        }
        Ok(())
    }

    pub fn remove_group(&mut self, id: GroupId) -> Result<(), LayerTreeError> {
        self.ensure_group(id)?;
        if id == self.root {
            return Err(LayerTreeError::RootGroup);
        }
        self.detach(LayerTreeNode::Group(id))?;
        let mut descendants = Vec::new();
        self.collect_descendants(id, &mut descendants);
        for descendant in descendants {
            match descendant {
                LayerTreeNode::Group(group) => {
                    self.groups.remove(&group);
                }
                LayerTreeNode::Layer(layer) => {
                    self.layers.remove(&layer);
                }
            }
        }
        self.groups.remove(&id);
        Ok(())
    }

    pub fn add_layer(
        &mut self,
        parent: GroupId,
        data: VectorLayer,
    ) -> Result<LayerId, LayerTreeError> {
        self.ensure_group(parent)?;
        let id = LayerId(self.allocate_id());
        let node = LayerNode {
            id,
            data,
            visible: true,
        };
        self.layers.insert(id, node);
        self.groups
            .get_mut(&parent)
            .expect("group existence checked")
            .children
            .push(LayerTreeNode::Layer(id));
        Ok(id)
    }

    pub fn update_layer(&mut self, id: LayerId, data: VectorLayer) -> Result<(), LayerTreeError> {
        let node = self.layer_node_mut(id)?;
        node.data = data;
        Ok(())
    }

    pub fn remove_layer(&mut self, id: LayerId) -> Result<(), LayerTreeError> {
        self.detach(LayerTreeNode::Layer(id))?;
        self.layers.remove(&id);
        Ok(())
    }

    pub fn attach(&mut self, parent: GroupId, node: LayerTreeNode) -> Result<(), LayerTreeError> {
        self.ensure_group(parent)?;
        match node {
            LayerTreeNode::Group(group) => {
                self.ensure_group(group)?;
                if group == self.root {
                    return Err(LayerTreeError::RootGroup);
                }
                if parent == group || self.is_descendant(parent, group) {
                    return Err(LayerTreeError::Cycle);
                }
            }
            LayerTreeNode::Layer(layer) => self.ensure_layer(layer)?,
        }
        self.detach(node)?;
        self.groups
            .get_mut(&parent)
            .expect("group existence checked")
            .children
            .push(node);
        Ok(())
    }

    pub fn detach(&mut self, node: LayerTreeNode) -> Result<(), LayerTreeError> {
        match node {
            LayerTreeNode::Group(group) => {
                self.ensure_group(group)?;
                if group == self.root {
                    return Err(LayerTreeError::RootGroup);
                }
            }
            LayerTreeNode::Layer(layer) => self.ensure_layer(layer)?,
        }
        if let Some(parent) = self.parent(node) {
            self.groups
                .get_mut(&parent)
                .expect("parent references are valid")
                .children
                .retain(|child| *child != node);
        }
        Ok(())
    }

    pub fn parent(&self, node: LayerTreeNode) -> Option<GroupId> {
        self.groups
            .values()
            .find_map(|group| group.children.contains(&node).then_some(group.id))
    }

    pub fn set_group_visible(&mut self, id: GroupId, visible: bool) -> Result<(), LayerTreeError> {
        self.group_mut(id)?.visible = visible;
        Ok(())
    }

    pub fn set_layer_visible(&mut self, id: LayerId, visible: bool) -> Result<(), LayerTreeError> {
        self.layer_node_mut(id)?.visible = visible;
        Ok(())
    }

    pub fn visible_layers(&self) -> Vec<&VectorLayer> {
        self.visible_layer_entries()
            .into_iter()
            .map(|(_, layer)| layer)
            .collect()
    }

    pub fn visible_layer_entries(&self) -> Vec<(LayerId, &VectorLayer)> {
        let mut layers = Vec::new();
        self.collect_visible_layers(self.root, &mut layers);
        layers
    }

    pub fn visible_bounds(&self) -> Option<MapBounds> {
        let mut bounds: Option<MapBounds> = None;
        for layer in self.visible_layers() {
            for feature in &layer.features {
                match &mut bounds {
                    Some(bounds) => bounds.union(feature.bounds),
                    None => bounds = Some(feature.bounds),
                }
            }
        }
        bounds
    }

    pub fn reproject(&mut self, target_crs: &str) -> Result<(), MapError> {
        let current_crs = self
            .metadata
            .as_ref()
            .map(|metadata| metadata.target_crs.clone());
        if self.layers.is_empty() {
            if let Some(metadata) = &mut self.metadata {
                metadata.target_crs = target_crs.into();
            }
            return Ok(());
        }
        let current_crs = current_crs.ok_or(MapError::MissingTargetCrs)?;
        if current_crs == target_crs {
            return Ok(());
        }
        for node in self.layers.values_mut() {
            node.data.reproject(&current_crs, target_crs)?;
        }
        if let Some(metadata) = &mut self.metadata {
            metadata.target_crs = target_crs.into();
        }
        Ok(())
    }

    fn allocate_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn ensure_group(&self, id: GroupId) -> Result<(), LayerTreeError> {
        if self.groups.contains_key(&id) {
            Ok(())
        } else {
            Err(LayerTreeError::UnknownGroup(id))
        }
    }

    fn ensure_layer(&self, id: LayerId) -> Result<(), LayerTreeError> {
        if self.layers.contains_key(&id) {
            Ok(())
        } else {
            Err(LayerTreeError::UnknownLayer(id))
        }
    }

    fn group_mut(&mut self, id: GroupId) -> Result<&mut LayerGroup, LayerTreeError> {
        self.groups
            .get_mut(&id)
            .ok_or(LayerTreeError::UnknownGroup(id))
    }

    fn layer_node_mut(&mut self, id: LayerId) -> Result<&mut LayerNode, LayerTreeError> {
        self.layers
            .get_mut(&id)
            .ok_or(LayerTreeError::UnknownLayer(id))
    }

    fn is_descendant(&self, candidate: GroupId, ancestor: GroupId) -> bool {
        let Some(group) = self.groups.get(&ancestor) else {
            return false;
        };
        group.children.iter().any(|child| match child {
            LayerTreeNode::Group(group) => {
                *group == candidate || self.is_descendant(candidate, *group)
            }
            LayerTreeNode::Layer(_) => false,
        })
    }

    fn collect_descendants(&self, id: GroupId, descendants: &mut Vec<LayerTreeNode>) {
        if let Some(group) = self.groups.get(&id) {
            for child in &group.children {
                descendants.push(*child);
                if let LayerTreeNode::Group(child) = child {
                    self.collect_descendants(*child, descendants);
                }
            }
        }
    }

    fn collect_visible_layers<'a>(
        &'a self,
        id: GroupId,
        layers: &mut Vec<(LayerId, &'a VectorLayer)>,
    ) {
        let Some(group) = self.groups.get(&id) else {
            return;
        };
        if !group.visible {
            return;
        }
        for child in &group.children {
            match child {
                LayerTreeNode::Group(group) => self.collect_visible_layers(*group, layers),
                LayerTreeNode::Layer(layer) => {
                    if let Some(node) = self.layers.get(layer)
                        && node.visible
                    {
                        layers.push((*layer, &node.data));
                    }
                }
            }
        }
    }
}
