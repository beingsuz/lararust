<?php

namespace Cases;

trait AliasHasLabel
{
    protected $label = null;

    public function getLabel()
    {
        return $this->label;
    }
}

class AliasField
{
    use AliasHasLabel {
        getLabel as getBaseLabel;
    }

    public function __construct(protected string $name)
    {
    }

    public function getLabel()
    {
        if (filled2($label = $this->getBaseLabel())) {
            return $label;
        }
        return ucfirst($this->name);
    }
}

function filled2($v)
{
    return $v !== null && $v !== '';
}

class AliasCheckboxList extends AliasField
{
    public function getLabel()
    {
        if ($this->label === null && $this->getRelationship()) {
            return 'rel';
        }
        return parent::getLabel();
    }

    public function getRelationship()
    {
        return null;
    }
}

class TraitAliasParentCall
{
    public function run()
    {
        return [(new AliasCheckboxList('permissions'))->getLabel(), (new AliasField('x'))->getLabel()];
    }
}
