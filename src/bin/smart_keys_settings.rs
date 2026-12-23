#![windows_subsystem = "windows"]
use tao::{event::{Event, WindowEvent}, event_loop::{ControlFlow, EventLoop}, window::WindowBuilder};
use wry::WebViewBuilder;
fn main() {
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new().with_title("SmartKeys").build(&event_loop).unwrap();
    let _webview = WebViewBuilder::new().with_html("<h1>Привет</h1>").build(&window).unwrap();
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event { *flow = ControlFlow::Exit }
    });
}
