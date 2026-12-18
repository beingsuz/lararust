<?php

namespace Cases;

class RealCart
{
    public static function items()
    {
        return ['a', 'b'];
    }
}

class AutoloadAlias
{
    public function run()
    {
        $log = [];
        $loader = function ($class) use (&$log) {
            $log[] = $class;
            if ($class === 'ShopCartAlias') {
                class_alias(RealCart::class, 'ShopCartAlias');
            }
        };
        spl_autoload_register($loader);
        $probe = class_exists('shopcartalias');
        $items = \ShopCartAlias::items();
        $exists = class_exists('NoSuchThingAnywhere');
        $again = \ShopCartAlias::items();
        $funcs = count(spl_autoload_functions()) >= 1;
        spl_autoload_unregister($loader);
        return [$probe, $items, $exists, $again, $funcs, in_array('ShopCartAlias', $log), in_array('NoSuchThingAnywhere', $log)];
    }
}
