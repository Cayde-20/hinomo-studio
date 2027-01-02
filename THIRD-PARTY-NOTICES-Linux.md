# Hinomo Studio for Linux: third-party notices

This supplement covers the Linux x86_64 build of `hinomo-desktop` with `custom-protocol`. It accompanies [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), which contains the engine, frontend and font notices, the SQLite attribution, the license texts of the 189 Rust crates shared with the Windows build and the source link for `option-ext 0.2.0` under MPL-2.0.

| Scope | Count | Target |
|---|---:|---|
| Rust runtime | 234 external crates | `x86_64-unknown-linux-gnu`, normal dependencies excluding procedural macros and workspace crates |

Every crate outside the shared set offers the MIT license. The WebView2 loader described in the shared notices is not part of this build.

The app links dynamically to the GTK 3, WebKitGTK 4.1, libsoup 3, GLib and D-Bus libraries of the user's distribution. The archive does not contain these libraries, FFmpeg, FFprobe, Python environments, model weights or NVIDIA software.

## Runtime Inventory

| License | Count | Crates |
|---|---:|---|
| Apache-2.0 | 2 | [sync_wrapper 1.0.3](https://crates.io/crates/sync_wrapper/1.0.3), [tao 0.38.0](https://crates.io/crates/tao/0.38.0) |
| Apache-2.0 AND ISC | 1 | [ring 0.17.14](https://crates.io/crates/ring/0.17.14) |
| Apache-2.0 AND MIT | 1 | [dpi 0.1.2](https://crates.io/crates/dpi/0.1.2) |
| Apache-2.0 OR BSL-1.0 | 1 | [ryu 1.0.23](https://crates.io/crates/ryu/1.0.23) |
| Apache-2.0 OR ISC OR MIT | 2 | [hyper-rustls 0.27.11](https://crates.io/crates/hyper-rustls/0.27.11), [rustls 0.23.49](https://crates.io/crates/rustls/0.23.49) |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 2 | [linux-raw-sys 0.12.1](https://crates.io/crates/linux-raw-sys/0.12.1), [rustix 1.1.7](https://crates.io/crates/rustix/1.1.7) |
| BSD-2-Clause OR Apache-2.0 OR MIT | 1 | [zerocopy 0.8.66](https://crates.io/crates/zerocopy/0.8.66) |
| BSD-3-Clause | 5 | [alloc-no-stdlib 3.0.0](https://crates.io/crates/alloc-no-stdlib/3.0.0), [alloc-stdlib 0.3.0](https://crates.io/crates/alloc-stdlib/0.3.0), [curve25519-dalek 4.1.4](https://crates.io/crates/curve25519-dalek/4.1.4), [ed25519-dalek 2.2.0](https://crates.io/crates/ed25519-dalek/2.2.0), [subtle 2.6.1](https://crates.io/crates/subtle/2.6.1) |
| BSD-3-Clause AND MIT | 1 | [brotli 9.1.6](https://crates.io/crates/brotli/9.1.6) |
| BSD-3-Clause OR MIT | 1 | [brotli-decompressor 6.4.2](https://crates.io/crates/brotli-decompressor/6.4.2) |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | 2 | [constant_time_eq 0.6.2](https://crates.io/crates/constant_time_eq/0.6.2), [dunce 1.0.5](https://crates.io/crates/dunce/1.0.5) |
| CDLA-Permissive-2.0 | 1 | [webpki-roots 1.0.12](https://crates.io/crates/webpki-roots/1.0.12) |
| ISC | 2 | [rustls-webpki 0.103.17](https://crates.io/crates/rustls-webpki/0.103.17), [untrusted 0.9.0](https://crates.io/crates/untrusted/0.9.0) |
| MIT | 62 | [atk 0.19.0](https://crates.io/crates/atk/0.19.0), [atk-sys 0.19.0](https://crates.io/crates/atk-sys/0.19.0), [bytes 1.12.2](https://crates.io/crates/bytes/1.12.2), [cairo-rs 0.22.11](https://crates.io/crates/cairo-rs/0.22.11), [cairo-sys-rs 0.22.9](https://crates.io/crates/cairo-sys-rs/0.22.9), [cfb 0.14.0](https://crates.io/crates/cfb/0.14.0), [dlopen2 0.8.2](https://crates.io/crates/dlopen2/0.8.2), [gdk 0.19.0](https://crates.io/crates/gdk/0.19.0), [gdk-pixbuf 0.22.11](https://crates.io/crates/gdk-pixbuf/0.22.11), [gdk-pixbuf-sys 0.22.9](https://crates.io/crates/gdk-pixbuf-sys/0.22.9), [gdk-sys 0.19.0](https://crates.io/crates/gdk-sys/0.19.0), [gdkwayland-sys 0.19.0](https://crates.io/crates/gdkwayland-sys/0.19.0), [gdkx11 0.19.0](https://crates.io/crates/gdkx11/0.19.0), [gdkx11-sys 0.19.0](https://crates.io/crates/gdkx11-sys/0.19.0), [generic-array 0.14.7](https://crates.io/crates/generic-array/0.14.7), [gio 0.22.11](https://crates.io/crates/gio/0.22.11), [gio-sys 0.22.11](https://crates.io/crates/gio-sys/0.22.11), [glib 0.22.11](https://crates.io/crates/glib/0.22.11), [glib-sys 0.22.11](https://crates.io/crates/glib-sys/0.22.11), [gobject-sys 0.22.9](https://crates.io/crates/gobject-sys/0.22.9), [gtk 0.19.0](https://crates.io/crates/gtk/0.19.0), [gtk-sys 0.19.0](https://crates.io/crates/gtk-sys/0.19.0), [http-body 1.1.0](https://crates.io/crates/http-body/1.1.0), [http-body-util 0.1.5](https://crates.io/crates/http-body-util/0.1.5), [hyper 1.13.1](https://crates.io/crates/hyper/1.13.1), [hyper-util 0.1.22](https://crates.io/crates/hyper-util/0.1.22), [infer 0.22.0](https://crates.io/crates/infer/0.22.0), [javascriptcore-rs 2.1.0](https://crates.io/crates/javascriptcore-rs/2.1.0), [javascriptcore-rs-sys 2.1.0](https://crates.io/crates/javascriptcore-rs-sys/2.1.0), [libsqlite3-sys 0.30.1](https://crates.io/crates/libsqlite3-sys/0.30.1), [memoffset 0.9.1](https://crates.io/crates/memoffset/0.9.1), [mio 1.2.6](https://crates.io/crates/mio/1.2.6), [pango 0.22.9](https://crates.io/crates/pango/0.22.9), [pango-sys 0.22.11](https://crates.io/crates/pango-sys/0.22.11), [phf 0.14.0](https://crates.io/crates/phf/0.14.0), [phf_shared 0.14.0](https://crates.io/crates/phf_shared/0.14.0), [plist 1.11.0](https://crates.io/crates/plist/1.11.0), [quick-xml 0.42.0](https://crates.io/crates/quick-xml/0.42.0), [rfd 0.18.0](https://crates.io/crates/rfd/0.18.0), [rusqlite 0.32.1](https://crates.io/crates/rusqlite/0.32.1), [slab 0.4.12](https://crates.io/crates/slab/0.4.12), [soup3 0.9.0](https://crates.io/crates/soup3/0.9.0), [soup3-sys 0.9.0](https://crates.io/crates/soup3-sys/0.9.0), [tokio 1.55.0](https://crates.io/crates/tokio/1.55.0), [tokio-util 0.7.20](https://crates.io/crates/tokio-util/0.7.20), [tower 0.5.3](https://crates.io/crates/tower/0.5.3), [tower-http 0.6.11](https://crates.io/crates/tower-http/0.6.11), [tower-layer 0.3.3](https://crates.io/crates/tower-layer/0.3.3), [tower-service 0.3.3](https://crates.io/crates/tower-service/0.3.3), [tracing 0.1.45](https://crates.io/crates/tracing/0.1.45), [tracing-core 0.1.37](https://crates.io/crates/tracing-core/0.1.37), [try-lock 0.2.5](https://crates.io/crates/try-lock/0.2.5), [urlpattern 0.6.0](https://crates.io/crates/urlpattern/0.6.0), [want 0.3.2](https://crates.io/crates/want/0.3.2), [webkit2gtk 3.1.0](https://crates.io/crates/webkit2gtk/3.1.0), [webkit2gtk-sys 3.1.0](https://crates.io/crates/webkit2gtk-sys/3.1.0), [winnow 0.7.15](https://crates.io/crates/winnow/0.7.15), [winnow 1.0.5](https://crates.io/crates/winnow/1.0.5), [x11 2.21.0](https://crates.io/crates/x11/2.21.0), [x11-dl 2.21.0](https://crates.io/crates/x11-dl/2.21.0), [zip 9.10.0](https://crates.io/crates/zip/9.10.0), [zmij 1.0.23](https://crates.io/crates/zmij/1.0.23) |
| MIT OR Apache-2.0 | 128 | [ahash 0.8.17](https://crates.io/crates/ahash/0.8.17), [anyhow 1.0.105](https://crates.io/crates/anyhow/1.0.105), [async-channel 2.5.0](https://crates.io/crates/async-channel/2.5.0), [atomic-waker 1.1.2](https://crates.io/crates/atomic-waker/1.1.2), [base64 0.22.1](https://crates.io/crates/base64/0.22.1), [base64 0.23.1](https://crates.io/crates/base64/0.23.1), [bitflags 2.13.2](https://crates.io/crates/bitflags/2.13.2), [block-buffer 0.10.4](https://crates.io/crates/block-buffer/0.10.4), [cfg-if 1.0.5](https://crates.io/crates/cfg-if/1.0.5), [concurrent-queue 2.5.0](https://crates.io/crates/concurrent-queue/2.5.0), [cookie 0.18.4](https://crates.io/crates/cookie/0.18.4), [cpufeatures 0.2.17](https://crates.io/crates/cpufeatures/0.2.17), [crc32fast 1.5.6](https://crates.io/crates/crc32fast/1.5.6), [crossbeam-channel 0.5.17](https://crates.io/crates/crossbeam-channel/0.5.17), [crossbeam-utils 0.8.23](https://crates.io/crates/crossbeam-utils/0.8.23), [crypto-common 0.1.7](https://crates.io/crates/crypto-common/0.1.7), [ctor 1.0.15](https://crates.io/crates/ctor/1.0.15), [dbus 0.9.12](https://crates.io/crates/dbus/0.9.12), [deranged 0.5.9](https://crates.io/crates/deranged/0.5.9), [digest 0.10.7](https://crates.io/crates/digest/0.10.7), [dirs 7.0.0](https://crates.io/crates/dirs/7.0.0), [dirs-sys 0.5.0](https://crates.io/crates/dirs-sys/0.5.0), [ed25519 2.2.3](https://crates.io/crates/ed25519/2.2.3), [equivalent 1.0.3](https://crates.io/crates/equivalent/1.0.3), [erased-serde 0.4.12](https://crates.io/crates/erased-serde/0.4.12), [errno 0.3.15](https://crates.io/crates/errno/0.3.15), [event-listener 5.4.2](https://crates.io/crates/event-listener/5.4.2), [event-listener-strategy 0.5.4](https://crates.io/crates/event-listener-strategy/0.5.4), [fallible-iterator 0.3.0](https://crates.io/crates/fallible-iterator/0.3.0), [fallible-streaming-iterator 0.1.9](https://crates.io/crates/fallible-streaming-iterator/0.1.9), [fastrand 2.5.0](https://crates.io/crates/fastrand/2.5.0), [field-offset 0.3.7](https://crates.io/crates/field-offset/0.3.7), [flate2 1.1.11](https://crates.io/crates/flate2/1.1.11), [fnv 1.0.7](https://crates.io/crates/fnv/1.0.7), [form_urlencoded 1.2.3](https://crates.io/crates/form_urlencoded/1.2.3), [fs2 0.4.3](https://crates.io/crates/fs2/0.4.3), [futures-channel 0.3.34](https://crates.io/crates/futures-channel/0.3.34), [futures-core 0.3.34](https://crates.io/crates/futures-core/0.3.34), [futures-executor 0.3.34](https://crates.io/crates/futures-executor/0.3.34), [futures-io 0.3.34](https://crates.io/crates/futures-io/0.3.34), [futures-sink 0.3.34](https://crates.io/crates/futures-sink/0.3.34), [futures-task 0.3.34](https://crates.io/crates/futures-task/0.3.34), [futures-util 0.3.34](https://crates.io/crates/futures-util/0.3.34), [getrandom 0.2.17](https://crates.io/crates/getrandom/0.2.17), [getrandom 0.3.4](https://crates.io/crates/getrandom/0.3.4), [getrandom 0.4.4](https://crates.io/crates/getrandom/0.4.4), [glob 0.3.4](https://crates.io/crates/glob/0.3.4), [hashbrown 0.14.5](https://crates.io/crates/hashbrown/0.14.5), [hashbrown 0.17.2](https://crates.io/crates/hashbrown/0.17.2), [hashlink 0.9.1](https://crates.io/crates/hashlink/0.9.1), [http 1.6.0](https://crates.io/crates/http/1.6.0), [httparse 1.10.1](https://crates.io/crates/httparse/1.10.1), [idna 1.1.0](https://crates.io/crates/idna/1.1.0), [idna_adapter 1.2.2](https://crates.io/crates/idna_adapter/1.2.2), [indexmap 2.15.0](https://crates.io/crates/indexmap/2.15.0), [ipnet 2.12.3](https://crates.io/crates/ipnet/2.12.3), [itoa 1.0.19](https://crates.io/crates/itoa/1.0.19), [json-patch 5.0.0](https://crates.io/crates/json-patch/5.0.0), [jsonptr 0.8.2](https://crates.io/crates/jsonptr/0.8.2), [keyboard-types 0.8.3](https://crates.io/crates/keyboard-types/0.8.3), [keyring 3.6.3](https://crates.io/crates/keyring/3.6.3), [libc 0.2.192](https://crates.io/crates/libc/0.2.192), [libdbus-sys 0.2.7](https://crates.io/crates/libdbus-sys/0.2.7), [linux-keyutils 0.2.6](https://crates.io/crates/linux-keyutils/0.2.6), [lock_api 0.4.14](https://crates.io/crates/lock_api/0.4.14), [log 0.4.35](https://crates.io/crates/log/0.4.35), [mime 0.3.18](https://crates.io/crates/mime/0.3.18), [muda 0.22.3](https://crates.io/crates/muda/0.22.3), [num-conv 0.2.2](https://crates.io/crates/num-conv/0.2.2), [once_cell 1.21.4](https://crates.io/crates/once_cell/1.21.4), [parking 2.2.1](https://crates.io/crates/parking/2.2.1), [parking_lot 0.12.5](https://crates.io/crates/parking_lot/0.12.5), [parking_lot_core 0.9.12](https://crates.io/crates/parking_lot_core/0.9.12), [percent-encoding 2.3.2](https://crates.io/crates/percent-encoding/2.3.2), [pin-project-lite 0.2.19](https://crates.io/crates/pin-project-lite/0.2.19), [powerfmt 0.2.1](https://crates.io/crates/powerfmt/0.2.1), [regex 1.13.2](https://crates.io/crates/regex/1.13.2), [regex-automata 0.4.19](https://crates.io/crates/regex-automata/0.4.19), [regex-syntax 0.8.12](https://crates.io/crates/regex-syntax/0.8.12), [reqwest 0.12.28](https://crates.io/crates/reqwest/0.12.28), [rustls-pki-types 1.16.0](https://crates.io/crates/rustls-pki-types/1.16.0), [scopeguard 1.2.0](https://crates.io/crates/scopeguard/1.2.0), [semver 1.0.28](https://crates.io/crates/semver/1.0.28), [serde 1.0.230](https://crates.io/crates/serde/1.0.230), [serde-untagged 0.1.9](https://crates.io/crates/serde-untagged/0.1.9), [serde_core 1.0.230](https://crates.io/crates/serde_core/1.0.230), [serde_json 1.0.157](https://crates.io/crates/serde_json/1.0.157), [serde_spanned 0.6.9](https://crates.io/crates/serde_spanned/0.6.9), [serde_spanned 1.1.3](https://crates.io/crates/serde_spanned/1.1.3), [serde_urlencoded 0.7.1](https://crates.io/crates/serde_urlencoded/0.7.1), [serde_with 3.25.0](https://crates.io/crates/serde_with/3.25.0), [serialize-to-javascript 0.1.2](https://crates.io/crates/serialize-to-javascript/0.1.2), [sha2 0.10.9](https://crates.io/crates/sha2/0.10.9), [signal-hook-registry 1.4.9](https://crates.io/crates/signal-hook-registry/1.4.9), [signature 2.2.0](https://crates.io/crates/signature/2.2.0), [siphasher 1.0.6](https://crates.io/crates/siphasher/1.0.6), [smallvec 1.16.7](https://crates.io/crates/smallvec/1.16.7), [socket2 0.6.7](https://crates.io/crates/socket2/0.6.7), [stable_deref_trait 1.2.1](https://crates.io/crates/stable_deref_trait/1.2.1), [tauri 2.13.1](https://crates.io/crates/tauri/2.13.1), [tauri-plugin-dialog 2.9.0](https://crates.io/crates/tauri-plugin-dialog/2.9.0), [tauri-plugin-fs 2.8.0](https://crates.io/crates/tauri-plugin-fs/2.8.0), [tauri-runtime 2.13.1](https://crates.io/crates/tauri-runtime/2.13.1), [tauri-runtime-wry 2.14.0](https://crates.io/crates/tauri-runtime-wry/2.14.0), [tauri-utils 2.11.1](https://crates.io/crates/tauri-utils/2.11.1), [tempfile 3.27.0](https://crates.io/crates/tempfile/3.27.0), [thiserror 2.0.21](https://crates.io/crates/thiserror/2.0.21), [time 0.3.55](https://crates.io/crates/time/0.3.55), [time-core 0.1.9](https://crates.io/crates/time-core/0.1.9), [tokio-rustls 0.26.6](https://crates.io/crates/tokio-rustls/0.26.6), [toml 0.8.23](https://crates.io/crates/toml/0.8.23), [toml 1.2.3+spec-1.1.0](https://crates.io/crates/toml/1.2.3+spec-1.1.0), [toml_datetime 0.6.11](https://crates.io/crates/toml_datetime/0.6.11), [toml_datetime 1.1.3+spec-1.1.0](https://crates.io/crates/toml_datetime/1.1.3+spec-1.1.0), [toml_edit 0.22.27](https://crates.io/crates/toml_edit/0.22.27), [toml_parser 1.1.7+spec-1.1.0](https://crates.io/crates/toml_parser/1.1.7+spec-1.1.0), [toml_write 0.1.2](https://crates.io/crates/toml_write/0.1.2), [toml_writer 1.2.0+spec-1.1.0](https://crates.io/crates/toml_writer/1.2.0+spec-1.1.0), [typed-path 0.13.0](https://crates.io/crates/typed-path/0.13.0), [typeid 1.0.3](https://crates.io/crates/typeid/1.0.3), [typenum 1.20.1](https://crates.io/crates/typenum/1.20.1), [url 2.5.9](https://crates.io/crates/url/2.5.9), [utf8_iter 1.1.0](https://crates.io/crates/utf8_iter/1.1.0), [utf_types 1.0.0](https://crates.io/crates/utf_types/1.0.0), [uuid 1.30.0](https://crates.io/crates/uuid/1.30.0), [web-time 1.1.0](https://crates.io/crates/web-time/1.1.0), [wry 0.58.2](https://crates.io/crates/wry/0.58.2), [zeroize 1.9.2](https://crates.io/crates/zeroize/1.9.2) |
| MIT OR Apache-2.0 OR Zlib | 1 | [raw-window-handle 0.6.2](https://crates.io/crates/raw-window-handle/0.6.2) |
| MPL-2.0 | 1 | [option-ext 0.2.0](https://crates.io/crates/option-ext/0.2.0) |
| Unicode-3.0 | 15 | [icu_collections 2.4.0](https://crates.io/crates/icu_collections/2.4.0), [icu_locale_core 2.4.0](https://crates.io/crates/icu_locale_core/2.4.0), [icu_normalizer 2.4.0](https://crates.io/crates/icu_normalizer/2.4.0), [icu_normalizer_data 2.4.0](https://crates.io/crates/icu_normalizer_data/2.4.0), [icu_properties 2.4.0](https://crates.io/crates/icu_properties/2.4.0), [icu_properties_data 2.4.0](https://crates.io/crates/icu_properties_data/2.4.0), [icu_provider 2.4.0](https://crates.io/crates/icu_provider/2.4.0), [litemap 0.8.3](https://crates.io/crates/litemap/0.8.3), [potential_utf 0.1.6](https://crates.io/crates/potential_utf/0.1.6), [tinystr 0.8.5](https://crates.io/crates/tinystr/0.8.5), [writeable 0.6.4](https://crates.io/crates/writeable/0.6.4), [yoke 0.8.4](https://crates.io/crates/yoke/0.8.4), [zerofrom 0.1.8](https://crates.io/crates/zerofrom/0.1.8), [zerotrie 0.2.5](https://crates.io/crates/zerotrie/0.2.5), [zerovec 0.11.9](https://crates.io/crates/zerovec/0.11.9) |
| Unlicense OR MIT | 4 | [aho-corasick 1.1.5](https://crates.io/crates/aho-corasick/1.1.5), [memchr 2.8.4](https://crates.io/crates/memchr/2.8.4), [same-file 1.0.6](https://crates.io/crates/same-file/1.0.6), [walkdir 2.5.1](https://crates.io/crates/walkdir/2.5.1) |
| Zlib | 1 | [zlib-rs 0.6.10](https://crates.io/crates/zlib-rs/0.6.10) |

## License texts

These texts cover the 45 crates that only the Linux build uses. Identical texts are listed once. `dlopen2 0.8.2` ships no license file and declares MIT: see its [crates.io page](https://crates.io/crates/dlopen2/0.8.2).

<details>
<summary>async-channel 2.5.0, concurrent-queue 2.5.0, event-listener 5.4.2, event-listener-strategy 0.5.4, x11 2.21.0, x11-dl 2.21.0</summary>

~~~~text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
~~~~

</details>

<details>
<summary>atk 0.19.0, cairo-rs 0.22.11, gdk 0.19.0, gdk-pixbuf 0.22.11, gdkx11 0.19.0, gio 0.22.11, glib 0.22.11, gtk 0.19.0, pango 0.22.9</summary>

~~~~text
The gtk-rs Project is licensed under the MIT license, see the LICENSE file or
<http://opensource.org/licenses/MIT>.

Copyrights in the gtk-rs Project project are retained by their contributors.
No copyright assignment is required to contribute to the gtk-rs Project
project.

For full authorship information, see the version control history.

This project provides interoperability with various GNOME libraries but
doesn't distribute any parts of them. Distributing compiled libraries and
executables that link to those libraries may be subject to terms of the GNU
LGPL or other licenses. For more information check the license of each GNOME
library.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>atk-sys 0.19.0, cairo-sys-rs 0.22.9, gdk-pixbuf-sys 0.22.9, gdk-sys 0.19.0, gdkwayland-sys 0.19.0, gdkx11-sys 0.19.0, gio-sys 0.22.11, glib-sys 0.22.11, gobject-sys 0.22.9, gtk-sys 0.19.0, pango-sys 0.22.11</summary>

~~~~text
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>dbus 0.9.12, libdbus-sys 0.2.7</summary>

~~~~text
Copyright (c) 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>errno 0.3.15</summary>

~~~~text
Copyright (c) 2014 Chris Wong

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
~~~~

</details>

<details>
<summary>field-offset 0.3.7</summary>

~~~~text
MIT License

Copyright (c) 2016-2021 Diggory Blake, and other contributors.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>futures-executor 0.3.34, futures-io 0.3.34</summary>

~~~~text
Copyright (c) 2016 Alex Crichton
Copyright (c) 2017 The Tokio Authors

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
~~~~

</details>

<details>
<summary>javascriptcore-rs 2.1.0</summary>

~~~~text
The MIT License (MIT)

Copyright (c) 2013-2021, The Gtk-rs Project Developers.
Copyright (c) 2021, Tauri Programme within The Commons Conservancy.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>javascriptcore-rs-sys 2.1.0, soup3 0.9.0, soup3-sys 0.9.0</summary>

~~~~text
The MIT License (MIT)

Copyright (c) 2013-2017, The Gtk-rs Project Developers.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>linux-keyutils 0.2.6</summary>

~~~~text
MIT License

Copyright (c) 2022 landhb

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>linux-raw-sys 0.12.1</summary>

~~~~text
Short version for non-lawyers:

`linux-raw-sys` is triple-licensed under Apache 2.0 with the LLVM Exception,
Apache 2.0, and MIT terms.


Longer version:

Copyrights in the `linux-raw-sys` project are retained by their contributors.
No copyright assignment is required to contribute to the `linux-raw-sys`
project.

Some files include code derived from Rust's `libstd`; see the comments in
the code for details.

Except as otherwise noted (below and/or in individual files), `linux-raw-sys`
is licensed under:

 - the Apache License, Version 2.0, with the LLVM Exception
   <LICENSE-Apache-2.0_WITH_LLVM-exception> or
   <http://llvm.org/foundation/relicensing/LICENSE.txt>
 - the Apache License, Version 2.0
   <LICENSE-APACHE> or
   <http://www.apache.org/licenses/LICENSE-2.0>,
 - or the MIT license
   <LICENSE-MIT> or
   <http://opensource.org/licenses/MIT>,

at your option.

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
~~~~

</details>

<details>
<summary>memoffset 0.9.1</summary>

~~~~text
Copyright (c) 2017 Gilad Naaman

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

</details>

<details>
<summary>parking 2.2.1</summary>

~~~~text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.

===============================================================================

Copyright 2014-2020 The Rust Project Developers

Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
<LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
option. All files in the project carrying such notice may not be
copied, modified, or distributed except according to those terms.
~~~~

</details>

<details>
<summary>rustix 1.1.7</summary>

~~~~text
Short version for non-lawyers:

`rustix` is triple-licensed under Apache 2.0 with the LLVM Exception,
Apache 2.0, and MIT terms.


Longer version:

Copyrights in the `rustix` project are retained by their contributors.
No copyright assignment is required to contribute to the `rustix`
project.

Some files include code derived from Rust's `libstd`; see the comments in
the code for details.

Except as otherwise noted (below and/or in individual files), `rustix`
is licensed under:

 - the Apache License, Version 2.0, with the LLVM Exception
   <LICENSE-Apache-2.0_WITH_LLVM-exception> or
   <http://llvm.org/foundation/relicensing/LICENSE.txt>
 - the Apache License, Version 2.0
   <LICENSE-APACHE> or
   <http://www.apache.org/licenses/LICENSE-2.0>,
 - or the MIT license
   <LICENSE-MIT> or
   <http://opensource.org/licenses/MIT>,

at your option.

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
~~~~

</details>

<details>
<summary>signal-hook-registry 1.4.9</summary>

~~~~text
Copyright (c) 2017 tokio-jsonrpc developers

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
~~~~

</details>

<details>
<summary>webkit2gtk 3.1.0</summary>

~~~~text
Copyright (c) 2016 Boucher, Antoni <bouanto@zoho.com>
Copyright (c) 2017-2021, The Gtk-rs Project Developers.
Copyright (c) 2021, Tauri Programme within The Commons Conservancy

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
~~~~

</details>

<details>
<summary>webkit2gtk-sys 3.1.0</summary>

~~~~text
Copyright (c) 2016 Boucher, Antoni <bouanto@zoho.com>

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
~~~~

</details>
