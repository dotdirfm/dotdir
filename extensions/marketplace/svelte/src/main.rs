fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotdir_component::serve(dotdir_svelte::Svelte)
}
