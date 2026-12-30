//! 腾盘引擎。界面、命令行、MCP 都通过这里做事；删除只有 `delete` 一个出口。
pub mod ai;
pub mod answer;
pub mod auto;
pub mod delete;
pub mod find;
pub mod guard;
pub mod items;
pub mod llm;
pub mod measure;
pub mod rules;
pub mod scan;
pub mod serve;
pub mod store;
pub mod sys;
