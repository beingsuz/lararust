<?php

namespace Cases;

trait Hello
{
    public $greeting = 'hello';

    public function say()
    {
        return 'Hello';
    }

    public function both()
    {
        return 'from Hello';
    }
}

trait World
{
    public function say()
    {
        return 'World';
    }

    public function both()
    {
        return 'from World';
    }
}

class Speaker
{
    use Hello, World {
        Hello::both insteadof World;
        World::both as worldBoth;
        World::say insteadof Hello;
    }

    public function say()
    {
        return 'class wins';
    }
}

class TraitConflicts
{
    public function run()
    {
        $s = new Speaker();
        return [$s->say(), $s->both(), $s->worldBoth(), $s->greeting];
    }
}
