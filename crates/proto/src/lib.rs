//! Generated protobuf types (buffa, under `proto`) and Connect service stubs
//! (under `connect`), mounted from the build's output tree one module pair
//! per proto package. Edit `proto/**/*.proto`, never these modules. The
//! scaffolder adds a nanoservice's package between the markers.

#![allow(missing_docs, clippy::all)]

pub mod proto {
    pub mod health {
        pub mod v1 {
            include!("../generated/health_v1/buffa/health.v1.rs");
        }
    }
    pub mod basable {
        pub mod config {
            pub mod v1 {
                include!("../generated/basable_config_v1/buffa/basable.config.v1.rs");
            }
        }
    }
    // basable:proto-modules-begin
    pub mod print {
        pub mod v1 {
            include!("../generated/print_v1/buffa/print.v1.rs");
        }
    }
    pub mod render {
        pub mod v1 {
            include!("../generated/render_v1/buffa/render.v1.rs");
        }
    }
    // basable:proto-modules-end
}

pub mod connect {
    pub mod health {
        pub mod v1 {
            include!("../generated/health_v1/connect/health.v1.rs");
        }
    }
    // basable:connect-modules-begin
    pub mod print {
        pub mod v1 {
            include!("../generated/print_v1/connect/print.v1.rs");
        }
    }
    pub mod render {
        pub mod v1 {
            include!("../generated/render_v1/connect/render.v1.rs");
        }
    }
    // basable:connect-modules-end
}
