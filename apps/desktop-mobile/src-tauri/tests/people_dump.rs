use desktop_mobile::core::{AppCore, AppOptions};
#[tokio::test]
async fn dump() {
    let dir = std::env::var("HOME").unwrap() + "/Library/Application Support/org.shoebox.desktop";
    let core = AppCore::open(dir, AppOptions::local_only()).await.unwrap();
    let list = core.people().await.unwrap();
    println!("PEOPLE on={} named={} groups={} hidden={}", list.on, list.people.len(), list.groups.len(), list.hidden.len());
    for p in &list.people { println!("  NAMED '{}' count={} cover_person={:?} name={:?}", p.name, p.count, p.cover.person, p.cover.name); }
    for g in &list.groups { println!("  GROUP {} count={} cover={:?}", g.id, g.count, g.cover.name); }
    let ln = core.ln().await.unwrap();
    let faces = ln.face_inputs(ln.face_model()).await.unwrap();
    println!("FACE_INPUTS {} dims={:?}", faces.len(), faces.first().map(|f| f.embedding.len()));
    let labels = ln.store().face_labels().await.unwrap();
    println!("LABELS {} (is_some={})", labels.len(), labels.iter().filter(|l| l.is.value.is_some()).count());

}
