//! Runs Chromium through CEF and draws the browser pages of Tsumugi's Linux
//! windows in it, as they ask over their sockets. Chromium starts the program
//! again for each of its own processes.

#[cfg(target_os = "linux")]
mod devtools;
#[cfg(target_os = "linux")]
mod link;
#[cfg(target_os = "linux")]
mod pages;
#[cfg(target_os = "linux")]
mod records;
#[cfg(target_os = "linux")]
mod renderer;

#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(browser::run());
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("tsumugi-cef: only Linux draws its pages in this program");
    std::process::exit(2);
}

#[cfg(target_os = "linux")]
mod browser {
    use std::path::Path;

    use cef::args::Args;
    use cef::*;
    use tsumugi_cef::{CONNECT, DATA};

    use crate::{pages, renderer};

    /// Runs until the last window has gone, and gives the exit code.
    pub fn run() -> i32 {
        // CEF speaks the version of its interface it is first asked about.
        api_hash(sys::CEF_API_VERSION_LAST, 0);
        let args = Args::new();
        let mut program = Program::new();
        let code = execute_process(
            Some(args.as_main_args()),
            Some(&mut program),
            std::ptr::null_mut(),
        );
        if code >= 0 {
            return code;
        }
        let given = args.as_cmd_line().map(|line| {
            [CONNECT, DATA].map(|name| {
                CefString::from(&line.switch_value(Some(&CefString::from(name)))).to_string()
            })
        });
        let Some([connect, data]) =
            given.filter(|given| given.iter().all(|path| Path::new(path).is_absolute()))
        else {
            eprintln!("tsumugi-cef: started by Tsumugi's window, with the socket it listens on");
            return 2;
        };
        let _ = pages::START.set(connect.into());
        // SAFETY: called before any other thread uses X.
        unsafe { ignore_x_errors() };
        without_core_dumps();
        let Some(here) = std::env::current_exe()
            .ok()
            .and_then(|program| Some(program.parent()?.to_path_buf()))
        else {
            return 1;
        };
        let path = |path: &Path| CefString::from(&*path.to_string_lossy());
        let settings = Settings {
            windowless_rendering_enabled: crate::wayland().into(),
            root_cache_path: CefString::from(data.as_str()),
            resources_dir_path: path(&here),
            locales_dir_path: path(&here.join("locales")),
            log_severity: LogSeverity::ERROR,
            // What Chromium writes goes to stderr, which the window drops
            // unless it is asked to debug.
            log_file: CefString::from("/dev/null"),
            ..Default::default()
        };
        if initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(&mut program),
            std::ptr::null_mut(),
        ) != 1
        {
            return match get_exit_code() {
                // The program running already for this data took the window on.
                PROCESS_NOTIFIED => 0,
                0 => 1,
                code => code,
            };
        }
        run_message_loop();
        shutdown();
        0
    }

    const PROCESS_NOTIFIED: i32 =
        sys::cef_resultcode_t::CEF_RESULT_CODE_NORMAL_EXIT_PROCESS_NOTIFIED as i32;

    #[link(name = "X11")]
    unsafe extern "C" {
        fn XSetErrorHandler(
            handler: Option<
                unsafe extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> i32,
            >,
        ) -> *mut std::ffi::c_void;
    }

    /// Xlib ends the program on an error unless told otherwise, and a window
    /// of Tsumugi's can go away while a request about it is on its way.
    unsafe fn ignore_x_errors() {
        unsafe extern "C" fn ignore(_: *mut std::ffi::c_void, _: *mut std::ffi::c_void) -> i32 {
            0
        }
        // SAFETY: the handler lives as long as the program.
        unsafe { XSetErrorHandler(Some(ignore)) };
    }

    /// Chromium hears that a page's process crashed only once the system has
    /// written its memory down, which takes many seconds and gigabytes.
    /// The processes it starts have the limit too.
    fn without_core_dumps() {
        let none = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: the limit is read from a value that outlives the call.
        unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
    }

    wrap_app! {
        struct Program;

        impl App {
            fn on_before_command_line_processing(
                &self,
                process_type: Option<&CefString>,
                command_line: Option<&mut CommandLine>,
            ) {
                let main = process_type.is_none_or(|kind| kind.to_string().is_empty());
                let Some(line) = command_line.filter(|_| main) else {
                    return;
                };
                for (name, value) in [
                    ("ozone-platform", if crate::wayland(){"wayland"}else{"x11"}),
                    // Else opening a page can ask to unlock the desktop's
                    // keyring, for cookies that WebKitGTK keeps as they are.
                    ("password-store", "basic"),
                ] {
                    line.append_switch_with_value(
                        Some(&CefString::from(name)),
                        Some(&CefString::from(value)),
                    );
                }
            }

            fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
                Some(Started::new())
            }

            fn render_process_handler(&self) -> Option<RenderProcessHandler> {
                Some(renderer::handler())
            }
        }
    }

    wrap_browser_process_handler! {
        struct Started;

        impl BrowserProcessHandler {
            fn on_context_initialized(&self) {
                if let Some(socket) = pages::START.get() {
                    pages::connect(socket);
                }
            }

            /// Another window started the program for the same data. Its
            /// pages are drawn here, as one Chromium can use the data.
            fn on_already_running_app_relaunch(
                &self,
                command_line: Option<&mut CommandLine>,
                _current_directory: Option<&CefString>,
            ) -> i32 {
                if let Some(line) = command_line {
                    let socket =
                        CefString::from(&line.switch_value(Some(&CefString::from(CONNECT))));
                    pages::connect(Path::new(&socket.to_string()));
                }
                1
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn wayland() -> bool {
    std::env::var_os("GDK_BACKEND").is_some_and(|s| s == "wayland")
}
