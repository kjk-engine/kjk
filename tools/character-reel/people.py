"""The people of the slider shots. Each has the sliders (-1 to 1), the look and the clothes."""
F = 'k1:p_bastilaba app=4 sex=f'; M = 'k1:p_carthba app=6 sex=m'
SOFT = dict(face_width=-.45, face_fat=-.6, jaw_width=-.55, jaw_taper=.5, chin_width=-.35, cheekbone_front=.35, cheek_fullness=-.3, eye_size=.35, nose_width=-.45, nose_tip_width=-.4, upper_lip=.25, brow_height=.25, brow_arch=.3)
PEOPLE = {
 'f1': (F, {**SOFT, 'eye_tilt': .25, 'nose_bridge_width': -.3}, dict(base='f_olive', hair='long_female', eye='eye_hazel_color', brow='brow_natural'), 'kotor_b_f'),
 'f2': (F, {**SOFT, 'upper_lip': .6, 'lower_lip': .6, 'nose_width': .15, 'cheekbone_width': .4, 'forehead_slope': -.2, 'head_height': .1}, dict(base='f_deep', hair='afro_female', eye='eye_dark_brown_color', brow='brow_full'), 'kotor_c_f'),
 'f3': (F, {'face_width': -.35, 'face_fat': -.7, 'jaw_width': -.3, 'nose_length': .35, 'nose_bump': .35, 'cheek_fullness': -.6, 'upper_lip': -.5, 'eye_bags': .4, 'brow_height': .2, 'ear_size': .3}, dict(base='f_old', hair='bob_female', eye='eye_grey_color', brow='brow_thin'), 'kotor_i_f'),
 'f4': (F, {**SOFT, 'nose_tip_up': .5, 'nose_length': -.35, 'eye_spacing': .2, 'chin_length': -.2}, dict(base='f_freckled', hair='braid_female', eye='eye_green_color', brow='brow_arched'), 'kotor_d_f'),
 'm1': (M, {'jaw_width': .35, 'chin_width': .35, 'chin_projection': .3, 'brow_ridge': .4, 'face_fat': -.5, 'nose_bridge': .3}, dict(base='m_weathered', hair='short_male', beard='beard_short', eye='eye_blue_grey_color', brow='brow_male_heavy'), 'kotor_e_m'),
 'm2': (M, {'face_fat': -.4, 'cheekbone_width': .4, 'upper_lip': .5, 'lower_lip': .5, 'nose_width': .5, 'jaw_taper': .2}, dict(base='m_deep', hair='buzz', beard='goatee', eye='eye_dark_brown_color', brow='brow_male'), 'kotor_f_m'),
 'm3': (M, {'nose_length': .5, 'nose_bump': .5, 'face_fat': -.6, 'cheek_fullness': -.6, 'ear_size': .5, 'eye_bags': .5, 'upper_lip': -.4}, dict(base='m_old', beard='beard_long', eye='eye_light_brown_color', brow='brow_male_heavy'), 'kotor_i_m')}
COLOURS = {'f3': {'hair': '0.30 0.295 0.285', 'brow': '0.4 0.38 0.36'}, 'f4': {'hair': '0.20 0.075 0.035', 'brow': '0.16 0.07 0.04'}, 'm3': {'beard': '0.32 0.315 0.30', 'brow': '0.45 0.44 0.42'}}
def dress(s, who):
    """Puts a person on. The camera lines that follow repeat the answer of `repro`, so nothing is lost."""
    _, sliders, look, wear = PEOPLE[who]
    s.cmd('character wear ' + wear)
    for k, v in look.items(): s.cmd(f'character {k} {v}')
    for k, v in COLOURS.get(who, {}).items(): s.cmd(f'character color {k} {v}')
    for k, v in sliders.items(): s.cmd(f'character slider {k} {v}')
