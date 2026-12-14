use std::{env, error::Error, net::SocketAddr};

pub(crate) struct Config {
    pub(crate) http_addr: SocketAddr,
    pub(crate) mongodb_uri: String,
}

impl Config {
    pub(crate) fn from_env() -> Result<Self, Box<dyn Error>> {
        let http_addr = match env::var("HTTP_ADDR") {
            Ok(value) => value,
            Err(env::VarError::NotPresent) => "0.0.0.0:3333".to_owned(),
            Err(error) => return Err(error.into()),
        };

        Ok(Self {
            http_addr: http_addr.parse()?,
            mongodb_uri: env::var("MONGODB_URI")?,
        })
    }
}
