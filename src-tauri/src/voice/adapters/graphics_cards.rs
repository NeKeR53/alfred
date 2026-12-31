//! Les cartes graphiques que Windows déclare.

use crate::voice::graphics::Adapter;

pub(in crate::voice) fn list() -> windows::core::Result<Vec<Adapter>> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND};
    // SAFETY : interfaces COM rendues par DXGI, libérées avec leur valeur ; aucun pointeur gardé.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut found = Vec::new();
        loop {
            let adapter = match factory.EnumAdapters1(found.len() as u32) {
                Ok(adapter) => adapter,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => return Ok(found),
                Err(error) => return Err(error),
            };
            let desc = adapter.GetDesc1()?;
            found.push(Adapter {
                software: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
                memory_mb: desc.DedicatedVideoMemory as u64 / (1024 * 1024),
            });
        }
    }
}
