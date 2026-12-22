//! Per-process module identities and real PE export/forwarder resolution.
//! The runtime owner captures files and maps images; this catalogue never
//! synthesizes exports, patches application code, or supplies kernel addresses.
use deados_pe::{Export, File, Symbol};
mod lifecycle;
use lifecycle::Lifecycle;
pub use lifecycle::ThreadPass;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModuleName {
    bytes: [u8; 64],
    length: usize,
}
impl ModuleName {
    pub fn new(name: &str) -> Result<Self, Error> {
        if name.is_empty()
            || name == "."
            || name == ".."
            || !name.bytes().all(|b| {
                (32..=126).contains(&b)
                    && !matches!(
                        b,
                        b'\\' | b'/' | b':' | b'*' | b'?' | b'"' | b'<' | b'>' | b'|'
                    )
            })
        {
            return Err(Error::Name);
        }
        let suffix = if name.contains('.') { "" } else { ".dll" };
        if name.len() + suffix.len() > 63 {
            return Err(Error::Name);
        }
        let mut result = Self {
            bytes: [0; 64],
            length: name.len() + suffix.len(),
        };
        for (out, byte) in result
            .bytes
            .iter_mut()
            .zip(name.bytes().chain(suffix.bytes()))
        {
            *out = byte.to_ascii_lowercase();
        }
        Ok(result)
    }
    /// Exact API set contracts with a shared host. Contracts with their own
    /// installed forwarder DLLs retain ordinary module identity. Resolution
    /// still requires a real host image and a matching PE export.
    pub fn host(self) -> Self {
        match self.as_str() {
            "api-ms-win-core-console-l1-1-0.dll"
            | "api-ms-win-core-datetime-l1-1-0.dll"
            | "api-ms-win-core-datetime-l1-1-1.dll"
            | "api-ms-win-core-debug-l1-1-0.dll"
            | "api-ms-win-core-errorhandling-l1-1-1.dll"
            | "api-ms-win-core-fibers-l1-1-0.dll"
            | "api-ms-win-core-fibers-l1-1-1.dll"
            | "api-ms-win-core-fibers-l1-1-2.dll"
            | "api-ms-win-core-file-l1-1-0.dll"
            | "api-ms-win-core-file-l1-2-0.dll"
            | "api-ms-win-core-file-l2-1-0.dll"
            | "api-ms-win-core-handle-l1-1-0.dll"
            | "api-ms-win-core-heap-l1-1-0.dll"
            | "api-ms-win-core-heap-l2-1-0.dll"
            | "api-ms-win-core-interlocked-l1-1-0.dll"
            | "api-ms-win-core-kernel32-legacy-l1-1-1.dll"
            | "api-ms-win-core-libraryloader-l1-1-0.dll"
            | "api-ms-win-core-libraryloader-l1-2-0.dll"
            | "api-ms-win-core-libraryloader-l1-2-1.dll"
            | "api-ms-win-core-localization-l1-2-0.dll"
            | "api-ms-win-core-localization-l1-2-1.dll"
            | "api-ms-win-core-localization-obsolete-l1-2-0.dll"
            | "api-ms-win-core-memory-l1-1-0.dll"
            | "api-ms-win-core-namedpipe-l1-1-0.dll"
            | "api-ms-win-core-processenvironment-l1-1-0.dll"
            | "api-ms-win-core-processthreads-l1-1-1.dll"
            | "api-ms-win-core-psapi-l1-1-0.dll"
            | "api-ms-win-core-realtime-l1-1-0.dll"
            | "api-ms-win-core-string-l1-1-0.dll"
            | "api-ms-win-core-synch-l1-1-0.dll"
            | "api-ms-win-core-sysinfo-l1-2-0.dll"
            | "api-ms-win-core-timezone-l1-1-0.dll"
            | "api-ms-win-core-util-l1-1-0.dll" => Self::new("kernel32.dll").expect("fixed host name"),
            "api-ms-win-core-registry-l1-1-0.dll"
            | "api-ms-win-security-base-l1-1-0.dll" => {
                Self::new("advapi32.dll").expect("fixed host name")
            }
            "api-ms-win-core-version-l1-1-0.dll"
            | "api-ms-win-core-version-l1-1-1.dll" => {
                Self::new("version.dll").expect("fixed host name")
            }
            "api-ms-win-crt-convert-l1-1-0.dll"
            | "api-ms-win-crt-environment-l1-1-0.dll"
            | "api-ms-win-crt-filesystem-l1-1-0.dll"
            | "api-ms-win-crt-heap-l1-1-0.dll"
            | "api-ms-win-crt-locale-l1-1-0.dll"
            | "api-ms-win-crt-math-l1-1-0.dll"
            | "api-ms-win-crt-multibyte-l1-1-0.dll"
            | "api-ms-win-crt-runtime-l1-1-0.dll"
            | "api-ms-win-crt-stdio-l1-1-0.dll"
            | "api-ms-win-crt-string-l1-1-0.dll"
            | "api-ms-win-crt-time-l1-1-0.dll"
            | "api-ms-win-crt-utility-l1-1-0.dll" => Self::new("ucrtbase.dll").expect("fixed host name"),
            _ => self,
        }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).expect("validated ASCII module name")
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Name,
    Capacity,
    Duplicate,
    Address,
    Overlap,
    Missing(ModuleName),
    ForwarderCycle,
    References,
    Handle,
    State,
    Pe(deados_pe::Error),
}
impl From<deados_pe::Error> for Error {
    fn from(error: deados_pe::Error) -> Self {
        Self::Pe(error)
    }
}
impl Error {
    pub fn pe(self) -> deados_pe::Error {
        match self {
            Self::Pe(e) => e,
            _ => deados_pe::Error::Unresolved,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Module<'f> {
    pub name: ModuleName,
    pub file: File<'f>,
    pub base: u64,
}
#[derive(Clone)]
pub struct Catalog<'f, const N: usize> {
    modules: [Option<Module<'f>>; N],
    length: usize,
    pinned: [bool; N],
    references: [u32; N],
    dependencies: [[bool; N]; N],
    paths: [[u16; 512]; N],
    path_lengths: [usize; N],
    lifecycle: [Lifecycle; N],
    initialization_serial: u64,
}
impl<'f, const N: usize> Default for Catalog<'f, N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<'f, const N: usize> Catalog<'f, N> {
    pub const fn new() -> Self {
        Self {
            modules: [None; N],
            length: 0,
            pinned: [false; N],
            references: [0; N],
            dependencies: [[false; N]; N],
            paths: [[0; 512]; N],
            path_lengths: [0; N],
            lifecycle: [Lifecycle::PENDING; N],
            initialization_serial: 0,
        }
    }
    pub fn len(&self) -> usize {
        self.length
    }
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }
    pub fn get(&self, index: usize) -> Option<Module<'f>> {
        self.modules.get(index).copied().flatten()
    }
    pub fn find(&self, name: &str) -> Option<usize> {
        let name = ModuleName::new(name).ok()?;
        self.modules[..self.length]
            .iter()
            .position(|m| m.is_some_and(|m| m.name == name))
    }
    pub fn index(&self, base: u64) -> Result<usize, Error> {
        self.modules[..self.length]
            .iter()
            .position(|m| m.is_some_and(|m| m.base == base))
            .ok_or(Error::Handle)
    }
    pub fn path(&self, index: usize) -> Option<&[u16]> {
        (index < self.length).then(|| &self.paths[index][..self.path_lengths[index]])
    }
    pub fn set_path(&mut self, index: usize, path: &[u16]) -> Result<(), Error> {
        if index >= self.length || path.len() > 512 || path.contains(&0) {
            return Err(Error::Name);
        }
        self.paths[index].fill(0);
        self.paths[index][..path.len()].copy_from_slice(path);
        self.path_lengths[index] = path.len();
        Ok(())
    }
    pub fn load_count(&self,index:usize)->Option<u32>{
        self.get(index)?;
        Some(if self.pinned[index]{u16::MAX as u32}else{self.references[index].max(1)})
    }
    pub fn pin_loaded(&mut self) {
        self.pinned[..self.length].fill(true);
    }
    pub fn pin(&mut self, base: u64) -> Result<(), Error> {
        let index = self.index(base)?;
        self.pinned[index] = true;
        Ok(())
    }
    pub fn retain(&mut self, base: u64) -> Result<(), Error> {
        let index = self.index(base)?;
        self.references[index] = self.references[index]
            .checked_add(1)
            .ok_or(Error::References)?;
        Ok(())
    }
    pub fn release(&mut self, base: u64) -> Result<(), Error> {
        let index = self.index(base)?;
        self.references[index] = self.references[index]
            .checked_sub(1)
            .ok_or(Error::References)?;
        Ok(())
    }
    pub fn unreachable(&self) -> [Option<Module<'f>>; N] {
        let mut live =
            core::array::from_fn::<_, N, _>(|i| self.pinned[i] || self.references[i] != 0);
        loop {
            let mut changed = false;
            for i in 0..self.length {
                if live[i] {
                    for j in 0..self.length {
                        if self.dependencies[i][j] && !live[j] {
                            live[j] = true;
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        core::array::from_fn(|i| {
            if i < self.length && !live[i] {
                self.modules[i]
            } else {
                None
            }
        })
    }
    pub fn remove(&mut self, base: u64) -> Result<(), Error> {
        let index = self.index(base)?;
        if !self.unreachable().iter().flatten().any(|m| m.base == base) {
            return Err(Error::References);
        }
        // Keep catalogue indices and dependency columns consistent together.
        for i in index..self.length - 1 {
            self.modules[i] = self.modules[i + 1];
            self.pinned[i] = self.pinned[i + 1];
            self.references[i] = self.references[i + 1];
            self.paths[i] = self.paths[i + 1];
            self.path_lengths[i] = self.path_lengths[i + 1];
            self.lifecycle[i] = self.lifecycle[i + 1];
            self.dependencies[i] = self.dependencies[i + 1];
        }
        for row in &mut self.dependencies {
            for j in index..self.length - 1 {
                row[j] = row[j + 1];
            }
            row[self.length - 1] = false;
        }
        self.length -= 1;
        self.modules[self.length] = None;
        self.pinned[self.length] = false;
        self.references[self.length] = 0;
        self.paths[self.length].fill(0);
        self.path_lengths[self.length] = 0;
        self.lifecycle[self.length] = Lifecycle::PENDING;
        self.dependencies[self.length].fill(false);
        Ok(())
    }
    pub fn link_imports(&mut self, index: usize) -> Result<(), Error> {
        let module = self.get(index).ok_or(Error::Handle)?;
        let mut edges = [false; N];
        module.file.imports(|library, symbol, _| {
            let (_, used) = self
                .resolve_dependencies(library, symbol)
                .map_err(Error::pe)?;
            for i in 0..N {
                edges[i] |= used[i];
            }
            Ok(())
        })?;
        for i in 0..N {
            self.dependencies[index][i] |= edges[i];
        }
        Ok(())
    }
    pub fn link_symbol(&mut self, base: u64, symbol: Symbol<'_>) -> Result<u64, Error> {
        let index = self.index(base)?;
        let name = self.get(index).unwrap().name;
        let (address, edges) = self.resolve_dependencies(name.as_str(), symbol)?;
        for i in 0..N {
            self.dependencies[index][i] |= edges[i];
        }
        Ok(address)
    }
    pub fn add(&mut self, name: &str, file: File<'f>, base: u64) -> Result<usize, Error> {
        let name = ModuleName::new(name)?;
        if self.get(0).is_some_and(|m| m.file.machine() != file.machine()) {
            return Err(Error::Pe(deados_pe::Error::Machine));
        }
        if self.length == N {
            return Err(Error::Capacity);
        }
        if self.find(name.as_str()).is_some() {
            return Err(Error::Duplicate);
        }
        let end = base
            .checked_add(u64::from(file.image_bytes))
            .ok_or(Error::Address)?;
        if base < 0x10000 || base & 0xffff != 0 || end > 0x0000_7fff_ffff_0000
            || !file.machine().address_range(base, file.image_bytes)
        {
            return Err(Error::Address);
        }
        for m in self.modules[..self.length].iter().flatten() {
            let other_end = m.base + u64::from(m.file.image_bytes);
            if base < other_end && m.base < end {
                return Err(Error::Overlap);
            }
        }
        let index = self.length;
        self.modules[index] = Some(Module { name, file: file.prepare_exports(), base });
        self.lifecycle[index] = if file.characteristics & 0x2000 != 0 || file.directory(9).is_some() {
            Lifecycle::PENDING
        } else {
            Lifecycle::EXECUTABLE
        };
        self.length += 1;
        Ok(index)
    }
    /// Report only dependencies of imports that are actually requested.
    /// Unused forwarders do not cause unrelated libraries to be loaded.
    pub fn missing_dependency(&self) -> Result<Option<ModuleName>, Error> {
        self.check_dependencies(|_, _, _| {})
    }

    pub fn check_dependencies(
        &self,
        mut unresolved: impl FnMut(&str, &str, Symbol<'_>),
    ) -> Result<Option<ModuleName>, Error> {
        let mut missing = None;
        let mut failure = None;
        for module in self.modules[..self.length].iter().flatten() {
            module.file.imports(|library, symbol, _| {
                if missing.is_none() && failure.is_none() {
                    match self.resolve(library, symbol) {
                        Ok(_) => {}
                        Err(Error::Missing(name)) => missing = Some(name),
                        Err(error) => {
                            unresolved(module.name.as_str(), library, symbol);
                            failure = Some(error);
                        }
                    }
                }
                Ok(())
            })?;
            if missing.is_some() || failure.is_some() {
                break;
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }
        Ok(missing)
    }
    pub fn resolve<'q>(&self, library: &'q str, symbol: Symbol<'q>) -> Result<u64, Error>
    where
        'f: 'q,
    {
        self.resolve_dependencies(library, symbol)
            .map(|(address, _)| address)
    }
    fn resolve_dependencies<'q>(
        &self,
        mut library: &'q str,
        mut symbol: Symbol<'q>,
    ) -> Result<(u64, [bool; N]), Error>
    where
        'f: 'q,
    {
        let mut dependencies = [false; N];
        let mut visited = [None; 64];
        for depth in 0..visited.len() {
            let name = ModuleName::new(library)?.host();
            let index = self.find(name.as_str()).ok_or(Error::Missing(name))?;
            dependencies[index] = true;
            if visited[..depth].contains(&Some((index, symbol))) {
                return Err(Error::ForwarderCycle);
            }
            visited[depth] = Some((index, symbol));
            let module = self.modules[index].expect("registered module");
            match module.file.export(symbol)? {
                Export::Address(rva) => {
                    return module
                        .base
                        .checked_add(u64::from(rva))
                        .map(|address| (address, dependencies))
                        .ok_or(Error::Address);
                }
                Export::Forwarder(text) => {
                    let (next_library, next_symbol) = text
                        .rsplit_once('.')
                        .ok_or(Error::Pe(deados_pe::Error::Import))?;
                    library = next_library;
                    symbol = if let Some(ordinal) = next_symbol.strip_prefix('#') {
                        Symbol::Ordinal(
                            ordinal
                                .parse()
                                .map_err(|_| Error::Pe(deados_pe::Error::Import))?,
                        )
                    } else {
                        if next_symbol.is_empty() {
                            return Err(Error::Pe(deados_pe::Error::Import));
                        }
                        Symbol::Name(next_symbol)
                    };
                }
            }
        }
        Err(Error::Capacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::fixtures;
    fn export(forwarder: Option<&str>) -> [u8; 0x400] {
        let mut b = fixtures::executable();
        fn put(b: &mut [u8], at: usize, n: u32) {
            b[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        put(&mut b, 0x108, 0x1100);
        put(&mut b, 0x10c, 0x100);
        put(&mut b, 0x310, 1);
        put(&mut b, 0x314, 1);
        put(&mut b, 0x318, 1);
        put(&mut b, 0x31c, 0x1140);
        put(&mut b, 0x320, 0x1150);
        put(&mut b, 0x324, 0x1160);
        put(
            &mut b,
            0x340,
            if forwarder.is_some() { 0x1180 } else { 0x1000 },
        );
        put(&mut b, 0x350, 0x1170);
        b[0x370..0x375].copy_from_slice(b"Test\0");
        if let Some(text) = forwarder {
            b[0x380..0x380 + text.len()].copy_from_slice(text.as_bytes());
        }
        b
    }
    #[test]
    fn exact_contracts_select_the_existing_shared_provider() {
        for (api, host) in [
            ("api-ms-win-core-version-l1-1-1", "version"),
            ("api-ms-win-security-base-l1-1-0", "advapi32"),
            ("api-ms-win-core-registry-l1-1-0", "advapi32"),
            ("api-ms-win-core-libraryloader-l1-2-1", "kernel32"),
            ("api-ms-win-crt-multibyte-l1-1-0", "ucrtbase"),
            ("api-ms-win-core-version-l1-1-9", "api-ms-win-core-version-l1-1-9"),
        ] {
            assert_eq!(ModuleName::new(api).unwrap().host(), ModuleName::new(host).unwrap());
        }
    }

    #[test]
    fn contracts_bind_only_to_live_hosts_and_follow_forwarders() {
        let api = "API-MS-WIN-CRT-string-l1-1-0";
        let unknown = "api-ms-win-crt-string-l1-1-9.dll";
        let forwarded = export(Some("api-ms-win-crt-string-l1-1-0.Test"));
        let body = export(None);
        let mut modules = Catalog::<2>::new();
        modules.add("root", File::parse(&forwarded).unwrap(), 0x140000000).unwrap();
        let symbol = Symbol::Name("Test");
        assert_eq!(
            modules.resolve(api, symbol),
            Err(Error::Missing(ModuleName::new("ucrtbase.dll").unwrap()))
        );
        modules.add("ucrtbase", File::parse(&body).unwrap(), 0x180000000).unwrap();
        assert_eq!(modules.resolve(api, symbol), Ok(0x180001000));
        assert_eq!(modules.resolve("root", symbol), Ok(0x180001000));
        assert_eq!(
            modules.resolve(unknown, symbol),
            Err(Error::Missing(ModuleName::new(unknown).unwrap()))
        );
        assert!(modules.resolve(api, Symbol::Name("Absent")).is_err());
    }
    #[test]
    fn module_catalogue_refuses_mixed_machine_images_without_publication() {
        let body = export(None);
        let mut arm = body;
        arm[0x84..0x86].copy_from_slice(&0xaa64u16.to_le_bytes());
        let native = File::parse(&body).unwrap();
        let foreign = File::parse(&arm).unwrap();
        let mut modules = Catalog::<2>::new();
        modules.add("root.exe", native, 0x140000000).unwrap();
        assert_eq!(
            modules.add("foreign.dll", foreign, 0x180000000),
            Err(Error::Pe(deados_pe::Error::Machine))
        );
        assert_eq!(modules.len(), 1);
        assert!(modules.find("foreign.dll").is_none());
    }

    #[test]
    fn balanced_loads_forwarder_dependencies_and_collection_preserve_startup_modules() {
        let body = export(None);
        let forward = export(Some("back.Test"));
        let mut modules = Catalog::<4>::new();
        modules
            .add("root.exe", File::parse(&body).unwrap(), 0x140000000)
            .unwrap();
        modules.pin_loaded();
        modules
            .add("front.dll", File::parse(&forward).unwrap(), 0x180000000)
            .unwrap();
        modules
            .add("back.dll", File::parse(&body).unwrap(), 0x190000000)
            .unwrap();
        modules.set_path(1, &[67, 58, 92, 102]).unwrap();
        modules.retain(0x180000000).unwrap();
        modules.retain(0x180000000).unwrap();
        assert_eq!(
            modules
                .link_symbol(0x180000000, Symbol::Name("Test"))
                .unwrap(),
            0x190001000
        );
        assert_eq!(modules.remove(0x190000000), Err(Error::References));
        modules.release(0x180000000).unwrap();
        assert!(modules.unreachable().iter().all(Option::is_none));
        let mut staged = modules.clone();
        staged.release(0x180000000).unwrap();
        assert_eq!(staged.unreachable().iter().flatten().count(), 2);
        assert!(modules.unreachable().iter().all(Option::is_none));
        staged.remove(0x180000000).unwrap();
        assert_eq!(staged.get(1).unwrap().name.as_str(), "back.dll");
        staged.remove(0x190000000).unwrap();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged.remove(0x140000000), Err(Error::References));
        assert_eq!(staged.release(0x140000000), Err(Error::References));
    }
    #[test]
    fn exported_names_ordinals_and_forwarded_dll_identity_resolve_to_user_images() {
        let first = export(Some("core.#1"));
        let second = export(None);
        let mut modules = Catalog::<4>::new();
        modules
            .add("user32.dll", File::parse(&first).unwrap(), 0x180000000)
            .unwrap();
        assert_eq!(
            modules.resolve("USER32.DLL", Symbol::Name("Test")),
            Err(Error::Missing(ModuleName::new("core.dll").unwrap()))
        );
        modules
            .add("core.dll", File::parse(&second).unwrap(), 0x190000000)
            .unwrap();
        assert_eq!(
            modules.resolve("user32", Symbol::Name("Test")),
            Ok(0x190001000)
        );
        assert_eq!(modules.resolve("core", Symbol::Ordinal(1)), Ok(0x190001000));
        assert_eq!(
            modules.resolve("core", Symbol::Name("Unknown")),
            Err(Error::Pe(deados_pe::Error::Unresolved))
        );
    }
    #[test]
    fn cycles_duplicate_names_and_overlapping_mappings_are_refused() {
        let first = export(Some("other.Test"));
        let second = export(Some("start.Test"));
        let mut modules = Catalog::<3>::new();
        let file = File::parse(&first).unwrap();
        modules.add("start.dll", file, 0x180000000).unwrap();
        assert_eq!(
            modules.add("START", file, 0x190000000),
            Err(Error::Duplicate)
        );
        assert_eq!(modules.add("other", file, 0x180000000), Err(Error::Overlap));
        modules
            .add("other.dll", File::parse(&second).unwrap(), 0x190000000)
            .unwrap();
        assert_eq!(
            modules.resolve("start", Symbol::Name("Test")),
            Err(Error::ForwarderCycle)
        );
    }
}
