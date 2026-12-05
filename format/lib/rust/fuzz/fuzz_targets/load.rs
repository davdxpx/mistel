//! A whole file on any bytes: load, evaluate in a runtime with a module and memory, a few passes, and the writer,
//! whose text must load again.
#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use mncf::evaluate::{Module, Runtime};

fuzz_target!(|data: &[u8]| {
    let Ok(f) = mncf::load(data, None) else { return };
    let mut rt = Runtime::new(f.platform.name);
    let image: Vec<u8> = (0..0x4000u32).map(|i| (i * 7 % 251) as u8).collect();
    let id = f.builds.first().and_then(|b| b.modules.first()).map(|(_, id)| id.clone());
    rt.modules.push(("main".into(), Module::new(id.as_deref(), 0x8000000, Some(Arc::new(image)), None, None)));
    rt.regions.push(("heap".into(), (0x10000000, 0x10000)));
    rt.memory = Some(Box::new(|a, n| {
        if (0x10000000..0x10010000).contains(&a) && n <= 0x100 {
            Some(vec![(a & 0xFF) as u8; n])
        } else {
            None
        }
    }));
    let _ = mncf::evaluate(&f, &rt, &mncf::Choices::default());
    let ids: Vec<String> = f.cheats.iter().map(|c| c.id.clone()).collect();
    let text = mncf::write::write_file(&f);
    let f = Arc::new(f);
    if let Ok(mut eng) = mncf::Engine::new(f, rt, &mncf::Choices::default(), 60.0) {
        for id in &ids {
            let _ = eng.switch(id, true);
        }
        for _ in 0..3 {
            eng.tick(None, None);
        }
        eng.stop();
    }
    assert!(mncf::load(text.as_bytes(), None).is_ok(), "the writer's text does not load");
});
