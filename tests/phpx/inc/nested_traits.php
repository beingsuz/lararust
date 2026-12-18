<?php

namespace Cases\Traits;

trait InnerMacro
{
    public static function hasMacroLike($name)
    {
        return $name === 'known';
    }
}

trait OuterDate
{
    use InnerMacro;

    public static function __callStatic($method, $parameters)
    {
        if (!static::hasMacroLike($method)) {
            return "missing:$method";
        }
        return "macro:$method";
    }
}
