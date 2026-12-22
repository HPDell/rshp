use std::{ffi::CStr, os::raw::c_char, ptr};

use proj_sys::{
    PJ_CONTEXT, PROJ_CRS_INFO, PROJ_CRS_LIST_PARAMETERS, proj_context_create, proj_context_destroy,
    proj_crs_info_list_destroy, proj_get_crs_info_list_from_database,
    proj_get_crs_list_parameters_create, proj_get_crs_list_parameters_destroy,
};
use rshp::CrsInfo;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CrsDatabaseError {
    #[error("cannot create a PROJ context")]
    Context,
    #[error("cannot create PROJ database query parameters")]
    Parameters,
    #[error("cannot read the PROJ CRS database")]
    Query,
}

#[derive(Clone, Debug)]
pub struct CrsEntry {
    pub info: CrsInfo,
    pub name: String,
    pub area: Option<String>,
    pub projection: Option<String>,
    pub deprecated: bool,
}

#[derive(Default)]
pub struct CrsDatabase {
    entries: Vec<CrsEntry>,
}

impl CrsDatabase {
    pub fn load() -> Result<Self, CrsDatabaseError> {
        let context = Context::new()?;
        let parameters = Parameters::new()?;
        // SAFETY: parameters points to a live PROJ_CRS_LIST_PARAMETERS allocated by PROJ.
        unsafe {
            (*parameters.0).allow_deprecated = 1;
        }
        let mut count = 0;
        // SAFETY: context and parameters are valid, auth_name NULL requests all authorities,
        // and count points to writable memory for the duration of the call.
        let list = unsafe {
            proj_get_crs_info_list_from_database(context.0, ptr::null(), parameters.0, &mut count)
        };
        if list.is_null() {
            return Err(CrsDatabaseError::Query);
        }
        let list = CrsInfoList(list);
        let mut entries = Vec::with_capacity(count.max(0) as usize);
        for index in 0..count.max(0) as usize {
            // SAFETY: list contains count pointers owned by PROJ and remains alive in this loop.
            let item = unsafe { *list.0.add(index) };
            if item.is_null() {
                continue;
            }
            // SAFETY: item is a valid PROJ_CRS_INFO pointer borrowed from list.
            let item = unsafe { &*item };
            let authority = text(item.auth_name);
            let code = text(item.code);
            if authority.is_empty() || code.is_empty() {
                continue;
            }
            let label = format!("{authority}:{code}");
            entries.push(CrsEntry {
                info: CrsInfo {
                    definition: label.clone(),
                    label,
                },
                name: text(item.name),
                area: optional_text(item.area_name),
                projection: optional_text(item.projection_method_name),
                deprecated: item.deprecated != 0,
            });
        }
        entries.sort_by(|left, right| left.info.label.cmp(&right.info.label));
        entries.dedup_by(|left, right| left.info.label == right.info.label);
        Ok(Self { entries })
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn search(&self, query: &str) -> impl Iterator<Item = &CrsEntry> {
        let query = query.trim().to_lowercase();
        self.entries.iter().filter(move |entry| {
            query.is_empty()
                || entry.info.label.to_lowercase().contains(&query)
                || entry.name.to_lowercase().contains(&query)
                || entry
                    .area
                    .as_deref()
                    .is_some_and(|area| area.to_lowercase().contains(&query))
                || entry
                    .projection
                    .as_deref()
                    .is_some_and(|projection| projection.to_lowercase().contains(&query))
        })
    }
}

struct Context(*mut PJ_CONTEXT);

impl Context {
    fn new() -> Result<Self, CrsDatabaseError> {
        // SAFETY: proj_context_create takes no arguments and returns an owned context or NULL.
        let context = unsafe { proj_context_create() };
        if context.is_null() {
            Err(CrsDatabaseError::Context)
        } else {
            Ok(Self(context))
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: self.0 is an owned PROJ context that has not been destroyed elsewhere.
        unsafe {
            proj_context_destroy(self.0);
        }
    }
}

struct Parameters(*mut PROJ_CRS_LIST_PARAMETERS);

impl Parameters {
    fn new() -> Result<Self, CrsDatabaseError> {
        // SAFETY: this allocates an owned PROJ parameter object with default values.
        let parameters = unsafe { proj_get_crs_list_parameters_create() };
        if parameters.is_null() {
            Err(CrsDatabaseError::Parameters)
        } else {
            Ok(Self(parameters))
        }
    }
}

impl Drop for Parameters {
    fn drop(&mut self) {
        // SAFETY: self.0 is an owned PROJ parameter object that is destroyed once here.
        unsafe {
            proj_get_crs_list_parameters_destroy(self.0);
        }
    }
}

struct CrsInfoList(*mut *mut PROJ_CRS_INFO);

impl Drop for CrsInfoList {
    fn drop(&mut self) {
        // SAFETY: self.0 is the owned list returned by proj_get_crs_info_list_from_database.
        unsafe {
            proj_crs_info_list_destroy(self.0);
        }
    }
}

fn text(value: *mut c_char) -> String {
    if value.is_null() {
        return String::new();
    }
    // SAFETY: PROJ returns NUL-terminated strings that remain valid while the list is alive.
    unsafe { CStr::from_ptr(value) }
        .to_string_lossy()
        .into_owned()
}

fn optional_text(value: *mut c_char) -> Option<String> {
    let value = text(value);
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_searches_proj_database() {
        let database = CrsDatabase::load().unwrap();
        assert!(database.len() > 1000);
        assert!(
            database
                .search("EPSG:4326")
                .any(|entry| entry.info.label == "EPSG:4326")
        );
        assert!(
            database
                .search("EPSG:3857")
                .any(|entry| entry.info.label == "EPSG:3857")
        );
        assert!(
            database
                .search("4547")
                .any(|entry| entry.info.label == "EPSG:4547")
        );
        assert!(database.search("mercator").count() > 10);
    }
}
