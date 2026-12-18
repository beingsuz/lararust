<?php

namespace Cases;

class Counter2
{
    private $count = 10;
}

class Macroable
{
    protected static $macros = [];

    public static function macro($name, $fn)
    {
        static::$macros[$name] = $fn;
    }

    public function __call($method, $args)
    {
        $macro = \Closure::bind(static::$macros[$method], $this, static::class);
        return $macro(...$args);
    }

    public $prefix = '>';
}

class Closures
{
    public function run()
    {
        $peek = function () {
            return $this->count;
        };
        $bound = \Closure::bind($peek, new Counter2(), Counter2::class);
        $called = $peek->call(new Counter2());
        $adder = fn ($x) => $x + 1;
        $len = strlen(...);
        $method = $this->shout(...);
        Macroable::macro('greet', function ($name) {
            return $this->prefix . ' hi ' . $name;
        });
        $static = static fn () => isset($this);
        return [$bound(), $called, $adder(1), $len('four'), $method('x'), (new Macroable())->greet('ada'), $static()];
    }

    private function shout($s)
    {
        return strtoupper($s) . '!';
    }
}
