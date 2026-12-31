//! The USB controller's packet buffers. The driver set these endpoints up and turns them on and
//! off, but nothing reads or writes them through it.

use core::sync::atomic::{compiler_fence, Ordering};

use embassy_rp::pac::{usb_dpram::regs::EpBufferControl, USB_DPRAM};
use embassy_usb::driver::EndpointAddress;

pub struct Port;

fn memory(offset: u16) -> *mut u8 {
    // Safety: the driver only hands out offsets inside this memory.
    unsafe { (USB_DPRAM.as_ptr() as *mut u8).add(offset.into()) }
}

/// Hand a buffer to the controller. It must see everything else before `available`.
fn give(register: impl Fn(EpBufferControl), mut value: EpBufferControl) {
    compiler_fence(Ordering::SeqCst);
    register(value);
    cortex_m::asm::delay(12);
    value.set_available(0, true);
    register(value);
}

impl logic::sound::Port for Port {
    fn receive(&mut self, address: EndpointAddress, packet: &mut [u8; 1024]) -> Option<usize> {
        let n = address.index();
        let endpoint = USB_DPRAM.ep_out_control(n - 1).read();
        let buffer = USB_DPRAM.ep_out_buffer_control(n);
        let state = buffer.read();
        // The controller sets `full`. Without it, the driver is just turning the endpoint on.
        if !endpoint.enable() || state.available(0) || !state.full(0) {
            return None;
        }
        let length = usize::from(state.length(0)).min(packet.len());
        // Safety: the controller leaves the buffer alone until it is given back.
        unsafe {
            core::ptr::copy_nonoverlapping(memory(endpoint.buffer_address()), packet.as_mut_ptr(), length)
        };
        let mut next = EpBufferControl(0);
        next.set_length(0, 1023);
        give(|v| buffer.write_value(v), next);
        Some(length)
    }

    fn wants_packet(&self, address: EndpointAddress) -> bool {
        let n = address.index();
        USB_DPRAM.ep_in_control(n - 1).read().enable()
            && !USB_DPRAM.ep_in_buffer_control(n).read().available(0)
    }

    /// Always DATA0, as isochronous packets are.
    fn send(&mut self, address: EndpointAddress, packet: &[u8]) {
        let n = address.index();
        let buffer = USB_DPRAM.ep_in_buffer_control(n);
        let at = USB_DPRAM.ep_in_control(n - 1).read().buffer_address();
        // Safety: the buffer is ours until it is given to the controller.
        unsafe { core::ptr::copy_nonoverlapping(packet.as_ptr(), memory(at), packet.len()) };
        let mut next = EpBufferControl(0);
        next.set_length(0, packet.len() as u16);
        next.set_full(0, true);
        give(|v| buffer.write_value(v), next);
    }
}
