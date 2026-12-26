//! Armor Glance's missing API mappings: player armor, FML's config folder, and slider setup.
use sunrise_compat::host::{AttributeView, EntityView, MemoryHost};
use sunrise_compat::{api, files, menus, network, Rt, V};

const LOCAL_PLAYER_ARMOR: &str = "net/minecraft/client/player/LocalPlayer.getArmorValue.()I";
const PLAYER_ARMOR: &str = "net/minecraft/world/entity/player/Player.getArmorValue.()I";
const LIVING_ARMOR: &str = "net/minecraft/world/entity/LivingEntity.getArmorValue.()I";
const FML_CONFIG_GET: &str = "net/neoforged/fml/loading/FMLPaths.get.()Ljava/nio/file/Path;";
const FML_PATHS: &str = "net/neoforged/fml/loading/FMLPaths";
const SLIDER_INIT: &str = "net/minecraft/client/gui/components/AbstractSliderButton.<init>.(IIIILnet/minecraft/network/chat/Component;D)V";
const SLIDER: &str = "net/minecraft/client/gui/components/AbstractSliderButton";
const LITERAL: &str = "net/minecraft/network/chat/Component.literal.(Ljava/lang/String;)Lnet/minecraft/network/chat/MutableComponent;";

fn view(value: f64) -> AttributeView {
    AttributeView { value, base: value, modifiers: Vec::new() }
}

const FML_CONFIG_FIELD: &str = "net/neoforged/fml/loading/FMLPaths.CONFIGDIR";
const SLIDER_VALUE_GET: &str = "net/minecraft/client/gui/components/AbstractSliderButton.getValue.()D";
const SLIDER_VALUE_SET: &str = "net/minecraft/client/gui/components/AbstractSliderButton.setValue.(D)V";
const SLIDER_MESSAGE_SET: &str = "net/minecraft/client/gui/components/AbstractSliderButton.setMessage.(Lnet/minecraft/network/chat/Component;)V";
const SLIDER_MESSAGE_GET: &str = "net/minecraft/client/gui/components/AbstractSliderButton.getMessage.()Lnet/minecraft/network/chat/Component;";

/// `LocalPlayer.getArmorValue()` and the other players' answer the armor attribute, floored;
/// without armor, a host attribute, or a game to ask it is 0.
#[test]
fn armor_value_is_the_armor_attribute_floored() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let mut host = MemoryHost { client: true, player_id: Some(1), ..MemoryHost::default() };
    host.attributes.insert((None, "minecraft:armor".into()), view(7.5));
    host.entities.push(EntityView {
        id: 7,
        kind: "minecraft:cow".into(),
        pos: [0.0, 64.0, 0.0],
        health: Some((10.0, 10.0)),
        ..EntityView::default()
    });
    host.attributes.insert((Some(7), "minecraft:armor".into()), view(7.0));
    rt.with_host(&mut host, |rt| {
        let local = network::local_player(rt);
        assert_eq!(api::call(rt, LOCAL_PLAYER_ARMOR, &[local]), V::I(7));
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

        let player = menus::server_player(rt, 1);
        assert_eq!(api::call(rt, PLAYER_ARMOR, &[player]), V::I(7));
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

        let cow = sunrise_compat::vanilla_entities::of(rt, 7, "minecraft:cow", None);
        assert_eq!(api::call(rt, LIVING_ARMOR, &[cow]), V::I(7));
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    });

    // No armor attribute from the host: vanilla's player default, 0.
    let mut host = MemoryHost { client: true, player_id: Some(1), ..MemoryHost::default() };
    host.entities.push(EntityView {
        id: 7,
        kind: "minecraft:cow".into(),
        pos: [0.0, 64.0, 0.0],
        health: Some((10.0, 10.0)),
        ..EntityView::default()
    });
    rt.with_host(&mut host, |rt| {
        let local = network::local_player(rt);
        assert_eq!(api::call(rt, LOCAL_PLAYER_ARMOR, &[local]), V::I(0));
        let player = menus::server_player(rt, 1);
        assert_eq!(api::call(rt, PLAYER_ARMOR, &[player]), V::I(0));
        let cow = sunrise_compat::vanilla_entities::of(rt, 7, "minecraft:cow", None);
        assert_eq!(api::call(rt, LIVING_ARMOR, &[cow]), V::I(0));
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    });

    // No host at all (coverage's probe on a bare object): still mapped, and 0.
    let bare = rt.new_object("net/minecraft/client/player/LocalPlayer");
    assert_eq!(api::call(&mut rt, LOCAL_PLAYER_ARMOR, &[bare]), V::I(0));
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}

/// `FMLPaths.CONFIGDIR.get()` is `<game_dir>/config` (or the host's config folder), and every
/// enum constant answers its own path, including a bare receiver the coverage probe passes.
#[test]
fn fml_config_dir_is_the_config_folder_of_the_game() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let dir = std::env::temp_dir().join(format!("sunrise-compat-armorglance-fml-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir_v = rt.string(&dir.to_string_lossy());
    rt.statics.insert(files::GAME_DIR, dir_v);

    let config = api::get_static(&mut rt, FML_CONFIG_FIELD);
    let path = api::call(&mut rt, FML_CONFIG_GET, &[config]);
    assert_eq!(rt.str_of(path), Some(dir.join("config").to_string_lossy().as_ref()));
    assert!(dir.join("config").is_dir(), "FML creates its config folder");
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // A FMLPaths object without a name (a bare object: how coverage probes the method) still
    // maps, to the game folder.
    let bare = rt.new_object(FML_PATHS);
    let root = api::call(&mut rt, FML_CONFIG_GET, &[bare]);
    assert_eq!(rt.str_of(root), Some(dir.to_string_lossy().as_ref()));
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    let _ = std::fs::remove_dir_all(&dir);
}

/// When the host exposes its config folder (`Host::config_dir`), FML's CONFIGDIR is that folder.
#[test]
fn fml_config_dir_prefers_the_hosts_config_folder() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let dir = std::env::temp_dir().join(format!("sunrise-compat-armorglance-host-config-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let game = dir.join("game");
    std::fs::create_dir_all(&game).unwrap();
    let dir_v = rt.string(&game.to_string_lossy());
    rt.statics.insert(files::GAME_DIR, dir_v);
    let config = dir.join("elsewhere/config");
    let mut host = MemoryHost { config_dir: Some(config.clone()), ..MemoryHost::default() };
    rt.with_host(&mut host, |rt| {
        let constant = api::get_static(rt, FML_CONFIG_FIELD);
        let path = api::call(rt, FML_CONFIG_GET, &[constant]);
        assert_eq!(rt.str_of(path), Some(config.to_string_lossy().as_ref()));
        assert!(config.is_dir(), "the config folder is created on demand");
        assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// `AbstractSliderButton`'s constructor runs `AbstractWidget`'s setup, keeps its value and
/// message, and the inherited and slider methods read and change them.
#[test]
fn slider_constructor_sets_widget_state_value_and_message() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let title = rt.string("Volume");
    let message = api::call(&mut rt, LITERAL, &[title]);
    let slider = rt.new_object(SLIDER);
    api::call(&mut rt, SLIDER_INIT, &[slider, V::I(10), V::I(20), V::I(120), V::I(20), message, V::D(0.25)]);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
    assert_eq!(rt.get_field(slider, "x"), V::I(10));
    assert_eq!(rt.get_field(slider, "y"), V::I(20));
    assert_eq!(rt.get_field(slider, "width"), V::I(120));
    assert_eq!(rt.get_field(slider, "height"), V::I(20));
    assert_eq!(rt.get_field(slider, "message"), message);
    assert_eq!(rt.get_field(slider, "value"), V::D(0.25));
    assert_eq!(rt.get_field(slider, "visible"), V::I(1));
    assert_eq!(rt.get_field(slider, "active"), V::I(1));

    let value = api::call(&mut rt, SLIDER_VALUE_GET, &[slider]);
    assert_eq!(value, V::D(0.25));
    api::call(&mut rt, SLIDER_VALUE_SET, &[slider, V::D(0.5)]);
    assert_eq!(rt.get_field(slider, "value"), V::D(0.5));
    // A slider's value stays in 0..1, as vanilla's.
    api::call(&mut rt, SLIDER_VALUE_SET, &[slider, V::D(2.0)]);
    assert_eq!(rt.get_field(slider, "value"), V::D(1.0));
    api::call(&mut rt, SLIDER_VALUE_SET, &[slider, V::D(-1.0)]);
    assert_eq!(rt.get_field(slider, "value"), V::D(0.0));

    let next = rt.string("Volume: 50%");
    let next_message = api::call(&mut rt, LITERAL, &[next]);
    api::call(&mut rt, SLIDER_MESSAGE_SET, &[slider, next_message]);
    assert_eq!(rt.get_field(slider, "message"), next_message);
    let read = api::call(&mut rt, SLIDER_MESSAGE_GET, &[slider]);
    assert_eq!(read, next_message);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}
