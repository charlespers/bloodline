//! A strip at the right side of one screen that no window uses: a surface of one clear point that asks for the room, as bars do.
use crate::paths::Result;
use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, RawFd};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{self, Anchor, ZwlrLayerSurfaceV1};

pub struct Strip {
    pub screen: String,
    room: i32,
    queue: EventQueue<Seen>,
    seen: Seen,
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
}
#[derive(Default)]
struct Seen {
    screens: Vec<(WlOutput, String)>,
    ready: bool,
    closed: bool,
}

impl Strip {
    pub fn new(screen: &str, room: i32) -> Result<Strip> {
        let text = |e: &dyn std::fmt::Display| format!("The desktop gave no room for the panel: {e}");
        let link = Connection::connect_to_env().map_err(|e| text(&e))?;
        let (globals, mut queue) = registry_queue_init::<Seen>(&link).map_err(|e| text(&e))?;
        let to = queue.handle();
        let compositor: WlCompositor = globals.bind(&to, 1..=4, ()).map_err(|e| text(&e))?;
        let shm: WlShm = globals.bind(&to, 1..=1, ()).map_err(|e| text(&e))?;
        let shell: ZwlrLayerShellV1 = globals.bind(&to, 1..=4, ()).map_err(|e| text(&e))?;
        // Before the fourth version a screen had no name.
        for global in globals.contents().clone_list().iter().filter(|g| g.interface == "wl_output" && g.version >= 4) {
            globals.registry().bind::<WlOutput, _, _>(global.name, 4, &to, ());
        }
        let mut seen = Seen::default();
        queue.roundtrip(&mut seen).map_err(|e| text(&e))?;
        let output = seen.screens.iter().find(|(_, name)| name == screen).map(|(output, _)| output.clone());

        let surface = compositor.create_surface(&to, ());
        let layer = shell.get_layer_surface(&surface, output.as_ref(), Layer::Background, "bloodline".into(), &to, ());
        layer.set_size(1, 1);
        layer.set_anchor(Anchor::Right);
        layer.set_exclusive_zone(room);
        // The mouse goes through it.
        surface.set_input_region(Some(&compositor.create_region(&to, ())));
        surface.commit();
        while !seen.ready {
            queue.blocking_dispatch(&mut seen).map_err(|e| text(&e))?;
            if seen.closed {
                return Err(text(&"the screen is gone"));
            }
        }
        // One point of four zeros, which is clear.
        let fd = unsafe { libc::memfd_create(c"bloodline".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(text(&std::io::Error::last_os_error()));
        }
        let point = unsafe { File::from_raw_fd(fd) };
        point.set_len(4).map_err(|e| text(&e))?;
        let buffer = shm.create_pool(point.as_fd(), 4, &to, ()).create_buffer(0, 1, 1, 4, Format::Argb8888, &to, ());
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        queue.roundtrip(&mut seen).map_err(|e| text(&e))?;
        Ok(Strip { screen: screen.into(), room, queue, seen, surface, layer })
    }
    /// Answers when his windows have been told.
    pub fn widen(&mut self, room: i32) -> Result<()> {
        if room != self.room {
            self.room = room;
            self.layer.set_exclusive_zone(room);
            self.surface.commit();
            self.queue.roundtrip(&mut self.seen).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn fd(&self) -> RawFd {
        self.queue.as_fd().as_raw_fd()
    }
    /// False when the screen is gone.
    pub fn hear(&mut self) -> Result<bool> {
        self.queue.flush().map_err(|e| e.to_string())?;
        if let Some(ready) = self.queue.prepare_read() {
            // Another part of the program may have read it. Then there is nothing, and that is fine.
            let _ = ready.read();
        }
        self.queue.dispatch_pending(&mut self.seen).map_err(|e| e.to_string())?;
        self.queue.flush().map_err(|e| e.to_string())?;
        Ok(!self.seen.closed)
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
    fn event(_: &mut Seen, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Seen>) {}
}
impl Dispatch<WlOutput, ()> for Seen {
    fn event(seen: &mut Seen, output: &WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Seen>) {
        if let wl_output::Event::Name { name } = event {
            seen.screens.push((output.clone(), name))
        }
    }
}
impl Dispatch<ZwlrLayerSurfaceV1, ()> for Seen {
    fn event(
        seen: &mut Seen,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Seen>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                seen.ready = true
            }
            zwlr_layer_surface_v1::Event::Closed => seen.closed = true,
            _ => {}
        }
    }
}
delegate_noop!(Seen: WlCompositor);
delegate_noop!(Seen: WlRegion);
delegate_noop!(Seen: WlShmPool);
delegate_noop!(Seen: ZwlrLayerShellV1);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: ignore WlShm);
delegate_noop!(Seen: ignore WlSurface);
