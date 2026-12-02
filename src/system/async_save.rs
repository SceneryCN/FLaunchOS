//! 后台原子写文件：把 JSON 落盘挪到单独的后台线程，不阻塞主线程的拖拽与滑块动画。
//!
//! 只用一条后台线程按顺序处理写入请求：后发起的保存一定覆盖先发起的，
//! 不会出现两个线程同时写同一个 `.tmp` 文件互相踩踏的问题。

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;
use std::thread;

struct WriteTask {
    file: PathBuf,
    contents: String,
}

static WRITER: OnceLock<Sender<WriteTask>> = OnceLock::new();

fn writer() -> &'static Sender<WriteTask> {
    WRITER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<WriteTask>();
        let _ = thread::Builder::new().name("flaunchos-save".into()).spawn(move || {
            for task in rx {
                write_atomic(&task.file, &task.contents);
            }
        });
        tx
    })
}

/// 异步把 `contents` 原子写入 `file`（先写临时文件再重命名，避免写到一半断电损坏存档）。
pub fn write_text(file: PathBuf, contents: String) {
    let _ = writer().send(WriteTask { file, contents });
}

fn write_atomic(file: &PathBuf, contents: &str) {
    if let Some(parent) = file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let temp = file.with_extension("json.tmp");
    if fs::write(&temp, contents).is_ok() {
        let _ = fs::rename(temp, file);
    }
}
