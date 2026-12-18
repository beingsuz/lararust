<?php

namespace Cases\Group;

function on($name)
{
    return "on:$name";
}

function trigger($name)
{
    return "trigger:$name";
}

class Tool
{
    public static function make()
    {
        return 'tool';
    }
}
