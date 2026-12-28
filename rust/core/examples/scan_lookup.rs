//! 只读扫描真实目录，模拟切换排序时旧预览与扫描批次交错到达。
use imageviewer_core::{
    catalog::{self, Batch, Catalog, Sort, SortKey, State},
    worker::Worker,
};
use std::{
    hint::black_box,
    path::PathBuf,
    sync::{atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

fn main() {
    let root = PathBuf::from(std::env::args_os().nth(1).expect("需要图片目录"));
    let mut paths = Vec::new();
    catalog::scan(
        &root,
        Sort::default(),
        &AtomicBool::new(false),
        &mut |batch| {
            match batch {
                Batch::Images(photos) => paths.extend(photos.into_iter().map(|p| p.path)),
                Batch::Finished(time) => println!("图片 {}，扫描 {:?}", paths.len(), time),
                Batch::Failed => panic!("无法扫描"),
                Batch::Prepared(_) => {}
            }
            true
        },
    );
    assert!(!paths.is_empty());
    let scanner = Worker::new("scan-bench").unwrap();
    let (notify, batches) = mpsc::channel();
    let (resume, next) = mpsc::channel();
    let directory = root.clone();
    let stream = scanner.start(
        || {},
        move |stop, send| {
            let sort = Sort {
                key: SortKey::Size,
                descending: false,
            };
            catalog::scan(&directory, sort, stop, &mut |batch| {
                let pause = matches!(batch, Batch::Images(_));
                send(batch) && notify.send(pause).is_ok() && (!pause || next.recv().is_ok())
            });
        },
    );
    let mut gallery = Catalog::new(root, stream);
    let mut elapsed = Duration::ZERO;
    let mut queries = 0;
    let mut results = Vec::with_capacity(paths.len());
    for images in batches {
        gallery.update();
        if !images {
            continue;
        }
        results.clear();
        let start = Instant::now();
        results.extend(paths.iter().map(|path| gallery.index(black_box(path))));
        elapsed += start.elapsed();
        queries += results.len();
        // 对照计算不计时，包含尚未扫描到的路径。
        for (path, &result) in paths.iter().zip(&results) {
            assert_eq!(
                result,
                gallery.photos().iter().position(|p| p.path == *path)
            );
        }
        resume.send(()).unwrap();
    }
    assert!(matches!(gallery.state, State::Ready(_)));
    assert_eq!(gallery.photos().len(), paths.len());
    println!("{queries} 次定位，共 {} ns", elapsed.as_nanos());
}
