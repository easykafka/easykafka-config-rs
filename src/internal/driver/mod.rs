//! The Kafka driver: the only module that may use `rdkafka`.

mod config;
mod consumer;
mod errors;
mod event;
mod throttle;
