// iOS entry: hand control to Rust. `main_rs` is exported by `#[bevy_main]`
// in mobile/src/lib.rs; winit then runs UIApplicationMain.
extern void main_rs(void);

int main(int argc, char *argv[]) {
    (void)argc;
    (void)argv;
    main_rs();
    return 0;
}
