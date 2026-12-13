# Build a timed job

Copy [delivery](../../../examples/delivery), [race](../../../examples/race) or [shop](../../../examples/shop) as a whole folder under resources. Use an empty destination. Start the server or type `start delivery` in its console for the first example.

- In free roam on flat open ground, type `/demodeliver`. The server requests a car and starts a 90-second clock. Travel 60 horizontal metres away before time runs out and stay there for a sample. Registration is not proof that the car appeared. Walking counts. The car stays available after a run; stop the resource to clear its cars.
- Type `/demolap`. Cross 40 horizontal metres from the start, wait for the notice, then return within five metres. The server checks every quarter second, not every frame. Two minutes ends the lap.
- Type `/demoshop`, then `/demoshop sky`. Only the server's list decides what message appears. No charge or permanent item.

These are practice routes using reported positions, not competition results. There are no map markers or wallet yet.
