"""All the props, and which sheet each is painted on."""
import cloths
import furniture
import heaps
import held
import lamps
import machines
import speeder
import stalls


class Model:
    def __init__(self, sheet, build, ground=True, standing=True, fine=1.0):
        """`ground`: it stands on the ground, and dirt gathers at its foot.
        `standing`: it takes baked light. `fine`: times the usual number of
        texels to a metre."""
        self.name, self.sheet, self.build, self.ground = build.__name__, sheet, build, ground
        self.standing, self.fine = standing, fine


def held_thing(build, fine=1.0):
    return Model("life_held", build, ground=False, standing=False, fine=fine)


MODELS = [
    Model("life_goods", furniture.life_crate),
    Model("life_goods", furniture.life_crate_b),
    Model("life_goods", furniture.life_bench),
    Model("life_goods", furniture.life_stool, fine=1.2),
    Model("life_goods", furniture.life_cardtable),
    Model("life_goods", furniture.life_barrel, fine=1.2),
    Model("life_goods", furniture.life_bucket, fine=1.2),
    Model("life_trade", heaps.life_junk),
    Model("life_trade", heaps.life_cables),
    Model("life_goods", heaps.life_cargo),
    Model("life_stall", stalls.life_stall),
    Model("life_trade", stalls.life_stand),
    Model("life_trade", furniture.life_shelf),
    Model("life_mach", machines.life_heater),
    Model("life_mach", machines.life_machine, fine=1.2),
    Model("life_mach", machines.life_panel, ground=False, fine=1.2),
    Model("life_mach", machines.life_console, fine=1.1),
    Model("life_yard", speeder.life_speeder),
    Model("life_yard", machines.life_lampline, ground=False),
    Model("life_yard", cloths.life_awning),
    Model("life_yard", cloths.life_canopy),
    Model("life_yard", cloths.life_tarp),
    Model("life_yard", cloths.life_shelter),
    Model("life_yard", cloths.life_bedroll),
    Model("life_yard", cloths.life_laundry, ground=False),
    held_thing(held.life_wrench, 1.3),
    held_thing(held.life_cup, 1.3),
    held_thing(held.life_bowl, 1.3),
    held_thing(held.life_cards, 1.3),
    held_thing(held.life_broom, 0.7),
    held_thing(held.life_box, 0.8),
    held_thing(held.life_box_e, 0.8),
    held_thing(held.life_credits, 1.5),
    held_thing(held.life_datapad, 1.3),
    Model("life_lamps", lamps.life_lamppost),
    Model("life_lamps", lamps.life_lampspan, ground=False),
    Model("life_lamps", lamps.life_spoon, ground=False, standing=False, fine=1.3),
    Model("life_lamps", lamps.life_part, ground=False, standing=False, fine=1.3),
]
