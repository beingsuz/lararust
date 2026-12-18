<?php

namespace Cases;

class ShadowBase
{
    private array $aliases = ['base'];
    private $secret = 'base-secret';

    public function __construct(private string $tag = 'base-tag')
    {
    }

    public function baseView()
    {
        $merged = [...$this->aliases, 'x'];
        $fn = fn () => $this->secret;
        return [$merged, $fn(), $this->tag];
    }

    public function setBase($v)
    {
        $this->aliases[] = $v;
    }
}

class ShadowChild extends ShadowBase
{
    protected $aliases;
    public $secret = 'child-secret';
    public $tag = 'child-tag';

    public function childView()
    {
        return [$this->aliases, $this->secret, $this->tag];
    }
}

class PrivateShadow
{
    public function run()
    {
        $c = new ShadowChild();
        $c->setBase('more');
        return [$c->baseView(), $c->childView(), $c->secret, (new ShadowBase())->baseView()];
    }
}
