fn main() {
    let a: Vec<String> = std::env::args().collect();
    let entrada = &a[1];
    let salida = &a[2];
    let bytes = std::fs::read(entrada).unwrap();
    let destino = ucx::Formato::de_extension(salida.rsplit('.').next().unwrap()).unwrap();
    let t = std::time::Instant::now();
    let r = ucx::convertir(&bytes, Some(entrada), destino, &ucx::Opciones::default()).unwrap();
    std::fs::write(salida, r).unwrap();
    eprintln!("{} ms", t.elapsed().as_millis());
}
