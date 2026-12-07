// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package composition

import (
	"errors"
	"slices"

	"github.com/TokenNotIncluded/lmm-api/extensions/internal/modules/devrel"
)

type DevRelConfig struct {
	SiteURL    string `toml:"site_url"`
	Repository string `toml:"repository"`
}

func (c DevRelConfig) Configured() bool { return c != (DevRelConfig{}) }

func (c DevRelConfig) Validate() error {
	if !c.Configured() {
		return nil
	}
	return devrel.Validate(c.SiteURL, c.Repository)
}

func validateDevRelSelection(cfg Config) error {
	if err := cfg.DevRel.Validate(); err != nil {
		return err
	}
	if slices.Contains(cfg.Selected, "devrel") != cfg.DevRel.Configured() {
		return errors.New("devrel requires explicit module selection and a complete public dataset configuration")
	}
	return nil
}

func (r *Runtime) composeDevRel(cfg Config) error {
	if !cfg.DevRel.Configured() {
		return nil
	}
	var err error
	r.DevRel, err = devrel.New(cfg.DevRel.SiteURL, cfg.DevRel.Repository)
	return err
}
