# {{NAME}} (`{{ID}}`)

This mod lets characters ride banthas in `{{GAME}}`.

`records/bantha.rec.toml` names the creatures and says how fast they go, how long
they can charge and where the riders sit. The creatures keep their own bodies,
health and scripts.

Check the mod after each change. An error names the file and the field, and it
says which values are allowed.

```sh
kjk mod check .
```

To try the mod, add it to a profile and start the game with that profile. In
KOTOR, three banthas stand in the second part of the Dune Sea on Tatooine. This
command starts the game next to them.

```sh
kjk --profile PROFILE play --stage tat_m18ab --at 134.0,152.5,86.0,90
```

Stand next to a bantha and press the use key to get on. Press it again to get
off. The forward key makes the bantha trot, the brake key makes it walk and the
boost key makes it charge.

To ride another creature, add the name of its template to `creatures` and change
the size and the places of the seats. A creature can only be in one record.
An enemy lets nobody ride it.
