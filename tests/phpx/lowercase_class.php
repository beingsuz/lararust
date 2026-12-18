<?php

namespace Cases;

class name
{
    public static $defaults = ['name' => 'x'];

    public function describe($name)
    {
        return "name:$name";
    }
}

class LowercaseClass
{
    public function run()
    {
        $n = new name();
        return [$n->describe('y'), name::$defaults, get_class($n)];
    }
}
