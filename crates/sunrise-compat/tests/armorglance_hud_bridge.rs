//! Armor Glance and AppleSkin HUD layers through the host's native layer registration bridge.
use sunrise_compat::gui::LayerPlacement;
use sunrise_compat::host::{GuiDraw, MemoryHost};
use sunrise_compat::{api, glue, Rt, V};

const REGISTER_ABOVE_ALL: &str =
    "net/neoforged/neoforge/client/event/RegisterGuiLayersEvent.registerAboveAll.(Ljava/lang/String;Lnet/minecraft/client/gui/LayeredDraw$Layer;)V";
const REGISTER_BELOW: &str =
    "net/neoforged/neoforge/client/event/RegisterGuiLayersEvent.registerBelow.(Ljava/lang/String;Ljava/lang/String;Lnet/minecraft/client/gui/LayeredDraw$Layer;)V";
const FOOD_LEVEL: &str = "net/neoforged/neoforge/client/gui/VanillaGuiLayers.FOOD_LEVEL";

fn fill_layer(rt: &mut Rt, id: u32, args: &[V]) -> Option<V> {
    if id != 2 {
        return None;
    }
    let g = args[1];
    api::call(rt, "net/minecraft/client/gui/GuiGraphics.fill.(IIIII)V", &[g, V::I(0), V::I(0), V::I(4), V::I(2), V::I(-1)]);
    Some(V::Void)
}

fn fill() -> GuiDraw {
    GuiDraw::Fill([[0.0, 0.0], [0.0, 2.0], [4.0, 2.0], [4.0, 0.0]], 0xFFFF_FFFF)
}

/// A mod's `RegisterGuiLayersEvent` layers are handed to the host's registrar with their
/// placement (Armor Glance's `registerAboveAll` and AppleSkin's `registerBelow` food), draw once
/// through the native layer callback, and are not drawn again by the legacy vanilla slot hooks.
/// A layer the host refuses stays on the legacy path.
#[test]
fn native_layer_registration_draws_each_mod_layer_once_and_keeps_lean_orders() {
    let mut rt = Rt::new();
    sunrise_compat::install();
    let mut host = MemoryHost { gui: [320, 240], client: true, ..MemoryHost::default() };
    rt.lambda_call = Some(fill_layer);

    let armor = rt.lambda_id("test/ArmorGlanceHud", 2, Vec::new());
    let armor_id = rt.string("armor_glance:hud");
    api::call(&mut rt, REGISTER_ABOVE_ALL, &[V::NULL, armor_id, armor]);

    let food = api::get_static(&mut rt, FOOD_LEVEL);
    let appleskin = rt.lambda_id("test/AppleSkinFood", 2, Vec::new());
    let appleskin_id = rt.string("appleskin:food_offset");
    api::call(&mut rt, REGISTER_BELOW, &[V::NULL, food, appleskin_id, appleskin]);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // Before any native registration AppleSkin draws at its legacy vanilla-anchored slot.
    glue::gui_layer(&mut rt, &mut host, "minecraft:food_level", true);
    assert_eq!(host.drawn_gui, vec![fill()]);
    host.drawn_gui.clear();

    let mut registered: Vec<(String, LayerPlacement)> = Vec::new();
    glue::register_gui_layers(&mut rt, &mut host, &mut |id, placement| {
        registered.push((id.to_owned(), placement.clone()));
        true
    });
    assert_eq!(
        registered,
        vec![
            ("armor_glance:hud".into(), LayerPlacement::AboveAll),
            ("appleskin:food_offset".into(), LayerPlacement::Below("minecraft:food_level".into())),
        ],
        "custom layers are offered in registration order with their placements"
    );

    // Each native slot draws its layer once through the same GuiGraphics bridge.
    glue::gui_layer_draw(&mut rt, &mut host, "armor_glance:hud");
    glue::gui_layer_draw(&mut rt, &mut host, "appleskin:food_offset");
    assert_eq!(host.drawn_gui, vec![fill(), fill()]);
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);

    // The legacy slots no longer draw the registered layers a second time.
    let before = host.drawn_gui.len();
    glue::gui_layer(&mut rt, &mut host, "minecraft:food_level", true);
    glue::gui_layer(&mut rt, &mut host, "minecraft:tab_list", false);
    assert_eq!(host.drawn_gui.len(), before, "no duplicate custom paint at the vanilla anchors");

    // A layer the host's registrar refuses stays on the legacy path.
    host.drawn_gui.clear();
    let rejected = rt.lambda_id("test/RejectedHud", 2, Vec::new());
    let rejected_id = rt.string("test:rejected");
    api::call(&mut rt, REGISTER_ABOVE_ALL, &[V::NULL, rejected_id, rejected]);
    let mut offered = Vec::new();
    glue::register_gui_layers(&mut rt, &mut host, &mut |id, _| {
        offered.push(id.to_owned());
        false
    });
    assert_eq!(offered, vec!["test:rejected".to_owned()]);
    assert!(host.drawn_gui.is_empty());
    glue::gui_layer(&mut rt, &mut host, "minecraft:tab_list", false);
    assert_eq!(host.drawn_gui, vec![fill()], "a refused layer still draws through its legacy anchor");
    assert!(rt.unmapped.is_empty(), "{:?}", rt.unmapped);
}
