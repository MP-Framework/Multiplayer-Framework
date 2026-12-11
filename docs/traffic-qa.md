# SixM traffic checks without human drivers

Run the headless transport check on a local ephemeral server:

    cargo test --locked -p larp-net --lib traffic_replay_observers_share_same_cars_over_350_metres -- --nocapture

The source and two simulated observers travel 350 m. Both observers must agree on
identity, owner, position and velocity for moving traffic, retain the same parked
car, and clear the moving car's history when it is removed.

Run a recorded route through the playback sampler (PowerShell):

    $env:SIXM_PATH = (Resolve-Path .\route.csv).Path
    cargo test --locked -p sixm --lib carries_a_recorded_drive -- --nocapture

The CSV uses time in milliseconds then X and Y; the launcher recorder's
extra columns are accepted. The test reports route length and samples, then mean
and worst horizontal error at 100 and 225 ms one-way delay with 0, 20 and 60 ms
jitter. The jitter cases drop one in twenty scheduled samples. These are
sampling errors against the chosen display time, not renderer offsets.

Reference baseline on four real routes (361–407 metres), at 225 ms one-way,
60 ms jitter and packet loss: mean 0.58–0.72 m, worst 4.23–4.67 m.

Neither check runs the game engine. A native acceptance readback is not proof
the car moved. For engine work, use an isolated game client with a scripted
driver and measure sustained position travel and the gap for the same vehicle
after recovery, not just the speed immediately after a native call.
