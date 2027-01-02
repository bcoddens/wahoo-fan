# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Lowered the minimum supported Rust version from 1.99 to 1.85 so the project
  builds on more toolchains. Pinned the transitive `uuid` dependency to 1.26.0
  (the latest version compatible with Rust 1.85).
- CI: use `actions/checkout@v4` instead of the nonexistent `v7`.
