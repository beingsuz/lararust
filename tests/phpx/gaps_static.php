<?php

namespace Cases;

class Counter
{
    protected static $count = 0;
    public static $registry = [];

    public static function bump()
    {
        static::$count++;
        self::$registry['k' . static::$count] = static::$count;
        return static::$count;
    }

    public function memo($x)
    {
        static $seen = [];
        $seen[] = $x;
        return count($seen);
    }
}

class StaticCase
{
    public function run()
    {
        Counter::bump();
        Counter::bump();
        $c = new Counter();
        $c->memo(1);
        $c->memo(2);
        return [Counter::bump(), Counter::$registry, $c->memo(3)];
    }
}
